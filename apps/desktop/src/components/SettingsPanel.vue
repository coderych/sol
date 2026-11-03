<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { DEFAULT_SETTINGS, type HostSettingsSnapshot, type SolSettings } from "@sol/core";
import { Button, ScrollArea } from "@sol/ui";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { registerHeaderContext, type HeaderContext } from "@/lib/header-context";
import AppHeader from "@/components/AppHeader.vue";
import GeneralSettings from "@/components/settings/GeneralSettings.vue";
import ShortcutSettings from "@/components/settings/ShortcutSettings.vue";
import AboutSettings from "@/components/settings/AboutSettings.vue";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";
import { setThemeMode } from "@/composables/use-theme";
import { asHostError, host, listenHost } from "@/lib/host";
import { matchesSettingsSection } from "@/lib/settings-search";

type SectionId = "general" | "shortcuts" | "about";
interface Transfer {
  value: SolSettings;
  revision: number;
  section: SectionId;
  scrollTop: number;
}

const props = defineProps<{
  active: boolean;
  detached: boolean;
  initialSection?: "general" | "shortcuts" | "about";
}>();
const emit = defineEmits<{ back: [] }>();
const { t, setLanguage } = useI18n();
const store = useSettings();

function copySettings(value: SolSettings): SolSettings {
  return JSON.parse(JSON.stringify(value)) as SolSettings;
}

const draft = reactive<SolSettings>(copySettings(DEFAULT_SETTINGS));
const section = ref<SectionId>("general");
watch(
  () => props.initialSection,
  (next) => {
    if (next) {
      section.value = next;
    }
  },
  { immediate: true },
);
const navSearch = ref("");
const headerContext = computed<HeaderContext>(() => ({
  name: t("nav.settingsTitle"),
  iconUrl: "/app-icon.png",
  presentation: props.detached ? "detached" : "embedded",
  subInput: { value: navSearch.value, placeholder: t("settings.search") },
  actions: [
    ...(props.detached
      ? [
          { id: "reload", label: t("more.reload"), group: "context" as const, icon: "reload" },
          { id: "attach", label: t("more.close"), group: "window" as const, icon: "close" },
        ]
      : [
          { id: "separate", label: t("more.separate"), group: "window" as const, icon: "separate" },
        ]),
    { id: "hide", label: t("more.hide"), group: "window", icon: "hide" },
    { id: "about", label: t("more.about"), group: "app", icon: "about" },
    { id: "quit", label: t("more.quit"), group: "app", icon: "quit" },
  ],
}));
registerHeaderContext({
  context: headerContext,
  action: handleHeaderAction,
  subInput: (value) => {
    navSearch.value = value;
  },
});
function handleHeaderAction(id: string): void {
  if (id === "back") handleBack();
  else if (id === "separate") openSeparate();
  else if (id === "attach") void attachToMain();
  else if (id === "reload") void reload();
  else if (id === "about") openAbout();
  else if (id === "quit") void host.appQuit();
  else if (id === "hide")
    void (props.detached ? host.windowControl("settings", "close") : host.windowHide());
  else if (id.startsWith("window:"))
    handleWindowAction(id.slice(7) as "close" | "minimize" | "maximize");
}
const baseRevision = ref(0);
const saving = ref(false);
const conflict = ref(false);
const localEdited = ref(false);
const saveError = ref<string | null>(null);
const header = ref<InstanceType<typeof AppHeader> | null>(null);
const contentRoot = ref<HTMLElement | null>(null);
let unlisteners: UnlistenFn[] = [];
let draftReady = false;
let autoSaveTimer: ReturnType<typeof setTimeout> | undefined;
let saveQueued = false;

const snapshot = computed<HostSettingsSnapshot | null>(() => store.snapshot.value);
const loading = computed(() => store.loading.value);
const loadError = computed(() => store.error.value);
const dirty = computed(() => {
  const current = snapshot.value;
  const baseline = current ? current.value : DEFAULT_SETTINGS;
  return JSON.stringify(draft) !== JSON.stringify(baseline);
});

const navItems = computed<Array<{ id: SectionId; label: string }>>(() => [
  { id: "general", label: t("nav.general") },
  { id: "shortcuts", label: t("nav.shortcuts") },
  { id: "about", label: t("nav.about") },
]);
const visibleNav = computed(() => {
  return navItems.value.filter((item) => matchesSettingsSection(item.id, navSearch.value));
});

function syncFrom(next: HostSettingsSnapshot): void {
  Object.assign(draft, copySettings(next.value));
  baseRevision.value = next.revision;
  conflict.value = false;
  localEdited.value = false;
}

watch(
  snapshot,
  (next) => {
    if (!next) {
      return;
    }
    // 保存响应由 handleSave 合并，避免覆盖请求期间的新修改。
    if (saving.value) {
      return;
    }
    if (!draftReady) {
      draftReady = true;
      syncFrom(next);
    } else if (!localEdited.value) {
      // 本窗口没有本地修改时，其他窗口的变更直接同步，不误报冲突。
      syncFrom(next);
    } else if (next.revision !== baseRevision.value) {
      // 搜索页切换展示模式不会修改其他字段；此时合并而不是误报冲突。
      const merged = { ...draft, displayMode: next.value.displayMode };
      if (JSON.stringify(merged) === JSON.stringify(next.value)) {
        draft.displayMode = next.value.displayMode;
        baseRevision.value = next.revision;
        conflict.value = false;
        localEdited.value = false;
      } else {
        conflict.value = true;
      }
    }
  },
  { immediate: true },
);

watch(visibleNav, (items) => {
  if (items.length > 0 && !items.some((item) => item.id === section.value)) {
    section.value = items[0]!.id;
  }
});

watch([navSearch, section], () => {
  void nextTick(() => {
    const viewport = scrollViewport();
    if (viewport) {
      viewport.scrollTop = 0;
    }
  });
});

function scrollViewport(): HTMLElement | null {
  return (
    contentRoot.value?.querySelector<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? null
  );
}

function storeTransfer(): void {
  if (!snapshot.value) {
    return;
  }
  const transfer: Transfer = {
    value: { ...draft },
    revision: baseRevision.value,
    section: section.value,
    scrollTop: scrollViewport()?.scrollTop ?? 0,
  };
  localStorage.setItem("sol.settings.transfer", JSON.stringify(transfer));
}

function applyTransfer(): void {
  const raw = localStorage.getItem("sol.settings.transfer");
  if (!raw) {
    return;
  }
  localStorage.removeItem("sol.settings.transfer");
  try {
    const transfer = JSON.parse(raw) as Transfer;
    if (snapshot.value && transfer.revision === snapshot.value.revision) {
      Object.assign(draft, transfer.value);
    }
    // 保存响应可能先更新 revision，页面位置仍应恢复。
    section.value = transfer.section;
    void nextTick(() => {
      const viewport = scrollViewport();
      if (viewport) {
        viewport.scrollTop = transfer.scrollTop;
      }
    });
  } catch {
    // 无效的跨窗口草稿直接忽略。
  }
}

function openSeparate(): void {
  storeTransfer();
  saveError.value = null;
  void host
    .windowOpenSettings()
    .then(() => emit("back"))
    .catch((cause) => {
      saveError.value = asHostError(cause).message;
    });
}

async function attachToMain(): Promise<void> {
  storeTransfer();
  try {
    await host.windowControl("settings", "attach");
  } catch (cause) {
    saveError.value = asHostError(cause).message;
  }
}

function handleBack(): void {
  if (props.detached) {
    void host.windowControl("settings", "close");
  } else {
    emit("back");
  }
}

function handleWindowAction(action: "close" | "minimize" | "maximize"): void {
  void host.windowControl("settings", action);
}

async function handleSave(): Promise<void> {
  if (saving.value) {
    saveQueued = true;
    return;
  }
  if (!dirty.value || conflict.value) {
    return;
  }
  saving.value = true;
  saveError.value = null;
  const submitted = copySettings(draft);
  try {
    const next = await store.save(submitted, baseRevision.value);
    baseRevision.value = next.revision;
    if (JSON.stringify(draft) === JSON.stringify(submitted)) {
      syncFrom(next);
    } else {
      localEdited.value = true;
      saveQueued = true;
    }
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") {
      conflict.value = true;
      saveError.value = t("settings.conflict");
    } else if (issue.code === "hotkey_conflict") {
      const baseline = snapshot.value?.value.hotkey;
      if (baseline && draft.hotkey !== baseline) {
        draft.hotkey = baseline;
      }
      saveError.value = t("settings.hotkeyConflict", {
        message: issue.detail ?? issue.message,
      });
    } else if (issue.code === "autostart_failed") {
      saveError.value = t("settings.autostartFailed", {
        message: issue.detail ?? issue.message,
      });
    } else {
      saveError.value = t("settings.saveFailed", {
        message: issue.detail ?? issue.message,
      });
    }
  } finally {
    saving.value = false;
    if (saveQueued) {
      saveQueued = false;
      clearTimeout(autoSaveTimer);
      void handleSave();
    }
  }
}

function scheduleAutoSave(): void {
  clearTimeout(autoSaveTimer);
  autoSaveTimer = setTimeout(() => {
    void handleSave();
  }, 120);
}

/** 快捷键/快捷动作选择后立即保存，避免按下新组合键时仍使用旧绑定。 */
function saveNow(): void {
  localEdited.value = true;
  clearTimeout(autoSaveTimer);
  void nextTick(() => handleSave());
}

watch(
  () => draft.theme,
  (theme) => setThemeMode(theme),
);

watch(
  () => draft.language,
  (language) => setLanguage(language),
);

watch(
  draft,
  () => {
    if (!draftReady) {
      return;
    }
    if (!dirty.value) {
      localEdited.value = false;
      return;
    }
    localEdited.value = true;
    if (conflict.value) {
      return;
    }
    scheduleAutoSave();
  },
  { deep: true },
);

async function reload(): Promise<void> {
  saveError.value = null;
  conflict.value = false;
  await store.load();
  if (snapshot.value) {
    syncFrom(snapshot.value);
  }
}

async function handleReset(scope: "general" | "hotkey"): Promise<void> {
  saveError.value = null;
  try {
    const next = await store.reset(scope, baseRevision.value);
    syncFrom(next);
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") {
      conflict.value = true;
      saveError.value = t("settings.conflict");
    } else {
      saveError.value = t("settings.saveFailed", {
        message: issue.detail ?? issue.message,
      });
    }
  }
}

function focusSearch(): void {
  header.value?.focusSearch();
}

function openAbout(): void {
  navSearch.value = "";
  section.value = "about";
}

function overlayOpen(): boolean {
  return (
    document.querySelector(
      '[data-slot="dropdown-menu-content"],[data-slot="select-content"],[data-slot="alert-dialog-content"],[data-slot="dialog-content"],[data-slot="quick-action-options"]',
    ) !== null
  );
}

function onKeydown(event: KeyboardEvent): void {
  if (!props.active || event.isComposing) {
    return;
  }
  if (event.key === "Escape" && !overlayOpen()) {
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.repeat) return;
    if (navSearch.value.trim().length > 0) {
      navSearch.value = "";
      return;
    }
    // 分离设置窗口只由标题栏关闭，Esc 不再隐藏整个窗口。
    if (!props.detached) {
      handleBack();
    }
  }
}

async function activate(): Promise<void> {
  if (!props.active) {
    return;
  }
  applyTransfer();
  await nextTick();
  if (!props.detached) {
    await host.windowSetSize(900, 620).catch(() => undefined);
    focusSearch();
  }
}

watch(
  () => props.active,
  (active) => {
    if (!active) {
      void host.hotkeySetRecording(false).catch(() => undefined);
    }
    void activate();
  },
);

onMounted(async () => {
  document.addEventListener("keydown", onKeydown, true);
  await store.ensureLoaded();
  if (snapshot.value) {
    syncFrom(snapshot.value);
  }
  applyTransfer();
  unlisteners.push(
    await listenHost("settings:attach-request", () => {
      if (props.detached) void attachToMain();
    }),
    await listenHost("nav:settings", () => {
      if (!props.detached) applyTransfer();
    }),
  );
  unlisteners.push(
    await listenHost("window:shown", () => {
      if (props.detached) {
        applyTransfer();
      }
      if (props.active) {
        focusSearch();
      }
    }),
  );
  unlisteners.push(
    await listenHost("window:hidden", () => {
      void host.hotkeySetRecording(false).catch(() => undefined);
    }),
  );
  await activate();
});

onBeforeUnmount(() => {
  document.removeEventListener("keydown", onKeydown, true);
  clearTimeout(autoSaveTimer);
  for (const unlisten of unlisteners) {
    unlisten();
  }
  unlisteners = [];
});
</script>

<template>
  <div class="flex h-full w-full p-px">
    <section
      class="sol-surface settings-panel flex min-h-0 w-full flex-col overflow-hidden rounded-xl"
    >
      <AppHeader ref="header" />

      <div class="flex min-h-0 flex-1">
        <aside class="w-44 shrink-0 border-r border-border">
          <ScrollArea class="h-full">
            <nav class="flex flex-col gap-1 p-2" :aria-label="t('nav.settingsTitle')">
              <button
                v-for="item in visibleNav"
                :key="item.id"
                type="button"
                class="rounded-md px-3 py-2 text-left text-sm transition-colors"
                :class="
                  section === item.id
                    ? 'bg-accent text-accent-foreground'
                    : 'text-muted-foreground hover:bg-hover-background hover:text-foreground'
                "
                :aria-current="section === item.id ? 'page' : undefined"
                @click="section = item.id"
              >
                {{ item.label }}
              </button>
              <p v-if="visibleNav.length === 0" class="px-3 py-2 text-xs text-muted-foreground">
                {{ t("settings.noMatch") }}
              </p>
            </nav>
          </ScrollArea>
        </aside>

        <div class="flex min-w-0 flex-1 flex-col bg-card">
          <div ref="contentRoot" class="min-h-0 flex-1">
            <ScrollArea class="h-full">
              <div class="p-4">
                <div
                  v-if="conflict || saveError"
                  class="mb-4 flex items-center justify-between gap-3 rounded-lg border border-border px-3 py-2 text-xs"
                >
                  <span class="min-w-0 truncate text-destructive">
                    {{ conflict ? t("settings.conflict") : saveError }}
                  </span>
                  <Button v-if="conflict" variant="outline" size="sm" @click="reload">
                    {{ t("settings.reload") }}
                  </Button>
                </div>

                <div
                  v-if="snapshot?.diagnostics.length"
                  class="mb-4 rounded-lg border border-border bg-muted px-3 py-2"
                >
                  <p class="text-xs font-medium">{{ t("settings.diagnostics") }}</p>
                  <ul class="mt-1 space-y-1">
                    <li
                      v-for="(diagnostic, index) in snapshot.diagnostics"
                      :key="`${diagnostic.code}-${index}`"
                      class="text-xs text-muted-foreground"
                    >
                      {{ diagnostic.message }}
                    </li>
                  </ul>
                </div>

                <p v-if="loading && !snapshot" class="text-sm text-muted-foreground">
                  {{ t("search.loading") }}
                </p>
                <p v-else-if="loadError && !snapshot" class="text-sm text-destructive">
                  {{ t("settings.loadFailed", { message: loadError.message }) }}
                </p>

                <template v-else-if="visibleNav.length > 0 && snapshot">
                  <GeneralSettings
                    v-if="section === 'general'"
                    :draft="draft"
                    :search="navSearch"
                    @reset="handleReset('general')"
                  />
                  <ShortcutSettings
                    v-else-if="section === 'shortcuts'"
                    :active="props.active"
                    :draft="draft"
                    :status="snapshot.hotkey"
                    @commit="saveNow"
                    @reset="handleReset('hotkey')"
                  />
                  <AboutSettings v-else />
                </template>
              </div>
            </ScrollArea>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>
