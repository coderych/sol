<script setup lang="ts">
import {
  computed,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch,
  type Component,
} from "vue";
import {
  PhInfo as AboutIcon,
  PhKeyboard as ShortcutsIcon,
  PhPuzzlePiece as PluginsIcon,
  PhSlidersHorizontal as GeneralIcon,
  PhUserCircle,
} from "@phosphor-icons/vue";
import {
  DEFAULT_SETTINGS,
  type HostSettingsSnapshot,
  type PluginInstallDraft,
  type SolSettings,
  type SettingsViewState,
} from "@sol/core";
import { Button, ScrollArea } from "@sol/ui";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { registerHeaderContext, type HeaderContext } from "@/lib/header-context";
import AppHeader from "@/components/AppHeader.vue";
import GeneralSettings from "@/components/settings/GeneralSettings.vue";
import ShortcutSettings from "@/components/settings/ShortcutSettings.vue";
import WorkspaceSettings from "@/components/settings/WorkspaceSettings.vue";
import WorkspaceLoginDialog from "@/components/settings/WorkspaceLoginDialog.vue";
import AboutSettings from "@/components/settings/AboutSettings.vue";
import PluginsManager from "@/components/PluginsManager.vue";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";
import { setThemeMode } from "@/composables/use-theme";
import { showToast } from "@/composables/use-toast";
import { asHostError, host, listenHost } from "@/lib/host";
import { matchesSettingsSection } from "@/lib/settings-search";
import { workspaceStateColor, workspaceStateKey, type WorkspaceStatus } from "@/lib/workspace";

type SectionId = "general" | "shortcuts" | "plugins" | "sync" | "about";

const props = defineProps<{
  active: boolean;
  detached: boolean;
  sectionRequest?: { section: SectionId };
  pluginSettingsId?: string | null;
  pluginManagerKey?: number;
}>();
const { t, setLanguage } = useI18n();
const store = useSettings();

function copySettings(value: SolSettings): SolSettings {
  return JSON.parse(JSON.stringify(value)) as SolSettings;
}

const draft = reactive<SolSettings>(copySettings(DEFAULT_SETTINGS));
const section = ref<SectionId>("general");
const workspace = ref<WorkspaceStatus>();
const workspaceError = ref("");
const loginOpen = ref(false);
const accountButton = ref<HTMLButtonElement>();
const lastAccount = ref("");
let loginTrigger: HTMLElement | null = null;
const canSignIn = computed(() => workspace.value?.configured && !workspace.value.account);
const accountLabel = computed(
  () => workspace.value?.account?.email || workspace.value?.account?.id || t("nav.sync"),
);
const pluginsManager = ref<InstanceType<typeof PluginsManager> | null>(null);
async function reviewPackage(draft: PluginInstallDraft): Promise<void> {
  section.value = "plugins";
  await nextTick();
  if (pluginsManager.value) await pluginsManager.value.reviewDraft(draft);
  else await host.pluginsDiscard(draft.token);
}
const navSearch = ref("");
watch(
  () => props.sectionRequest,
  (next) => {
    if (next) {
      navSearch.value = "";
      section.value = next.section;
    }
  },
  { immediate: true },
);
const pinned = ref(false);
async function syncPinned(): Promise<void> {
  if (!props.detached || !("__TAURI_INTERNALS__" in window)) {
    pinned.value = false;
    return;
  }
  pinned.value = await getCurrentWindow()
    .isAlwaysOnTop()
    .catch(() => false);
}
const headerContext = computed<HeaderContext>(() => ({
  name: t("nav.settingsTitle"),
  contextLabel: t(section.value === "plugins" ? "plugins.title" : `nav.${section.value}`),
  iconUrl: "/app-icon.png",
  presentation: props.detached ? "detached" : "embedded",
  subInput: { value: navSearch.value, placeholder: t("settings.search") },
  actions: [
    ...(props.detached
      ? [
          {
            id: "pin",
            label: t(pinned.value ? "header.unpin" : "header.pin"),
            icon: pinned.value ? "unpin" : "pin",
          },
        ]
      : []),
    props.detached
      ? { id: "attach", label: t("header.attach"), icon: "attach" }
      : { id: "separate", label: t("more.separate"), icon: "separate" },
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
  else if (id === "pin") {
    void host
      .windowControl("settings", pinned.value ? "unpin" : "pin")
      .then(syncPinned)
      .catch((cause) => (saveError.value = asHostError(cause).message));
  } else if (id.startsWith("window:"))
    handleWindowAction(id.slice(7) as "close" | "minimize" | "maximize");
}
const baseRevision = ref(0);
const saving = ref(false);
const migrating = ref(false);
const scrolls: Record<string, number> = {};
let restoring = false;
let transferSequence = 0;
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

const navItems = computed<Array<{ id: SectionId; label: string; icon: Component }>>(() => [
  { id: "general", label: t("nav.general"), icon: GeneralIcon },
  { id: "shortcuts", label: t("nav.shortcuts"), icon: ShortcutsIcon },
  { id: "plugins", label: t("plugins.title"), icon: PluginsIcon },
  { id: "about", label: t("nav.about"), icon: AboutIcon },
]);
const visibleNav = computed(() => {
  return navItems.value.filter((item) => matchesSettingsSection(item.id, navSearch.value));
});

function openAccount(event: MouseEvent): void {
  if (canSignIn.value) {
    loginTrigger = event.currentTarget as HTMLElement;
    loginOpen.value = true;
  } else {
    openSync();
  }
}

function openSync(): void {
  navSearch.value = "";
  section.value = "sync";
}

function restoreLoginFocus(): void {
  if (props.active && !loginOpen.value) {
    const heading =
      workspace.value?.account &&
      contentRoot.value?.querySelector<HTMLElement>("#workspace-identity");
    (heading || (loginTrigger?.isConnected ? loginTrigger : accountButton.value))?.focus();
  }
  loginTrigger = null;
}

function syncFrom(next: HostSettingsSnapshot): void {
  // 页面也可能在广播之后收到旧保存/重置响应，草稿不能回退。
  const confirmed =
    snapshot.value && snapshot.value.revision > next.revision ? snapshot.value : next;
  Object.assign(draft, copySettings(confirmed.value));
  baseRevision.value = confirmed.revision;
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
  if (section.value === "sync" && !navSearch.value.trim()) return;
  if (items.length > 0 && !items.some((item) => item.id === section.value)) {
    section.value = items[0]!.id;
  }
});

watch(section, (next, previous) => {
  loginOpen.value = false;
  if (restoring) return;
  scrolls[previous] = scrollViewport()?.scrollTop ?? 0;
  void nextTick(() => {
    const viewport = scrollViewport();
    if (viewport) viewport.scrollTop = scrolls[next] ?? 0;
  });
});
watch(navSearch, () => {
  if (restoring) return;
  void nextTick(() => {
    const viewport = scrollViewport();
    if (viewport) viewport.scrollTop = 0;
  });
});

function scrollViewport(): HTMLElement | null {
  return (
    contentRoot.value?.querySelector<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? null
  );
}

function captureView(): SettingsViewState {
  scrolls[section.value] = scrollViewport()?.scrollTop ?? 0;
  return {
    value: copySettings(draft),
    revision: baseRevision.value,
    section: section.value,
    search: navSearch.value,
    scrolls: { ...scrolls },
    navigationScroll:
      contentRoot.value
        ?.closest("section")
        ?.querySelector<HTMLElement>("aside [data-slot='scroll-area-viewport']")?.scrollTop ?? 0,
  };
}

let transferLoad: Promise<void> | null = null;
function applyTransfer(): Promise<void> {
  if (transferLoad) return transferLoad;
  transferLoad = restoreTransfer().finally(() => {
    transferLoad = null;
  });
  return transferLoad;
}

async function restoreTransfer(): Promise<void> {
  const sequence = ++transferSequence;
  try {
    const transfer = await host.settingsTransferGet();
    if (!transfer || sequence !== transferSequence) return;
    restoring = true;
    Object.assign(draft, copySettings(transfer.value));
    baseRevision.value = transfer.revision;
    localEdited.value = true;
    conflict.value = snapshot.value !== null && snapshot.value.revision !== transfer.revision;
    if (conflict.value) saveError.value = t("settings.conflict");
    Object.assign(scrolls, transfer.scrolls);
    section.value = transfer.section;
    navSearch.value = transfer.search;
    await nextTick();
    const viewport = scrollViewport();
    if (viewport) viewport.scrollTop = scrolls[transfer.section] ?? 0;
    const navigation = contentRoot.value
      ?.closest("section")
      ?.querySelector<HTMLElement>("aside [data-slot='scroll-area-viewport']");
    if (navigation) navigation.scrollTop = transfer.navigationScroll;
  } catch (cause) {
    saveError.value = asHostError(cause).message;
  } finally {
    restoring = false;
  }
}

async function migrate(target: "main" | "settings"): Promise<void> {
  if (migrating.value || !snapshot.value) return;
  migrating.value = true;
  clearTimeout(autoSaveTimer);
  saveError.value = null;
  try {
    while (saving.value) await new Promise((resolve) => setTimeout(resolve, 10));
    await host.settingsTransfer(target, captureView());
  } catch (cause) {
    saveError.value = asHostError(cause).message;
  } finally {
    migrating.value = false;
  }
}

function openSeparate(): void {
  void migrate("settings");
}
async function attachToMain(): Promise<void> {
  await migrate("main");
}

function handleBack(): void {
  if (props.detached) {
    void host.windowControl("settings", "close");
  } else {
    void host.windowEscape();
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
      if (snapshot.value && snapshot.value.revision > next.revision) {
        conflict.value = true;
        saveError.value = t("settings.conflict");
      } else {
        saveQueued = true;
      }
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
  if (migrating.value || restoring) return;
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
    if (!draftReady || migrating.value || restoring) {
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
defineExpose({ focusSearch });

function overlayOpen(): boolean {
  return (
    document.querySelector(
      '[data-slot="dropdown-menu-content"],[data-slot="select-content"],[data-slot="alert-dialog-content"],[data-slot="dialog-content"],[data-slot="quick-action-options"],[data-slot="tooltip-content"]',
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
    // 内嵌设置退栈；分离设置只最小化，窗口与会话都保留。
    void host.windowEscape().catch(() => undefined);
  }
}

async function activate(): Promise<void> {
  if (!props.active) {
    return;
  }
  await applyTransfer();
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
      loginOpen.value = false;
      void host.hotkeySetRecording(false).catch(() => undefined);
    }
    void activate();
  },
);

let disposed = false;
onMounted(async () => {
  try {
    const stop = await listenHost<WorkspaceStatus>("workspace:status", (next) => {
      workspace.value = next;
      workspaceError.value = "";
    });
    if (disposed) {
      stop();
      return;
    }
    unlisteners.push(stop);
  } catch {
    // Browser previews may have no native event channel.
  }
  try {
    const initial = await host.workspaceStatus();
    workspace.value ??= initial; // A status event may have arrived during the read.
  } catch (cause) {
    if (!workspace.value) workspaceError.value = asHostError(cause).message;
  }
});
watch(
  () => workspace.value?.account,
  (account, previous) => {
    if (account) {
      lastAccount.value = "";
      if (loginOpen.value) {
        loginOpen.value = false;
        openSync();
        showToast(t("workspace.signedIn"));
      }
    } else if (previous && !workspace.value?.error) {
      lastAccount.value = previous.email || previous.id;
    }
  },
  { flush: "sync" },
);

onMounted(async () => {
  document.addEventListener("keydown", onKeydown, true);
  await store.ensureLoaded();
  if (snapshot.value) {
    syncFrom(snapshot.value);
  }
  await applyTransfer();
  unlisteners.push(
    await listenHost("settings:attach-request", () => {
      if (props.detached) void attachToMain();
    }),
    await listenHost("nav:settings", () => {
      if (!props.detached) void applyTransfer();
    }),
  );
  unlisteners.push(
    await listenHost("window:shown", () => {
      if (props.detached) {
        void applyTransfer();
        void syncPinned();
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
  if (props.detached) await syncPinned();
  await activate();
});

onBeforeUnmount(() => {
  disposed = true;
  transferSequence++;
  document.removeEventListener("keydown", onKeydown, true);
  clearTimeout(autoSaveTimer);
  for (const unlisten of unlisteners) {
    unlisten();
  }
  unlisteners = [];
});
</script>

<template>
  <div class="flex h-full w-full">
    <section
      class="sol-surface settings-panel flex min-h-0 w-full flex-col overflow-hidden rounded-xl"
      :inert="migrating"
    >
      <AppHeader ref="header" />

      <div class="flex min-h-0 flex-1">
        <aside class="flex w-44 shrink-0 flex-col border-r border-border">
          <ScrollArea class="min-h-0 flex-1">
            <nav class="flex flex-col gap-1 p-2" :aria-label="t('nav.settingsTitle')">
              <button
                v-for="item in visibleNav"
                :key="item.id"
                type="button"
                class="flex items-center gap-2.5 rounded-md px-3 py-2 text-left text-sm transition-colors"
                :class="
                  section === item.id
                    ? 'bg-accent text-accent-foreground'
                    : 'text-muted-foreground hover:bg-hover-background hover:text-foreground'
                "
                :aria-current="section === item.id ? 'page' : undefined"
                @click="section = item.id"
              >
                <component
                  :is="item.icon"
                  class="size-4 shrink-0"
                  :class="section === item.id ? 'text-foreground' : 'text-muted-foreground'"
                  aria-hidden="true"
                />
                <span class="truncate">{{ item.label }}</span>
              </button>
              <p v-if="visibleNav.length === 0" class="px-3 py-2 text-xs text-muted-foreground">
                {{ t("settings.noMatch") }}
              </p>
            </nav>
          </ScrollArea>
          <div class="border-t border-border p-2">
            <button
              ref="accountButton"
              type="button"
              class="flex w-full items-center gap-1.5 rounded-md px-1.5 py-1 text-left text-xs hover:bg-hover-background"
              :class="{ 'text-muted-foreground hover:text-foreground': !workspace?.account }"
              :aria-haspopup="canSignIn ? 'dialog' : undefined"
              :aria-expanded="canSignIn ? loginOpen : undefined"
              :aria-current="!canSignIn && section === 'sync' ? 'page' : undefined"
              :disabled="!workspace && !workspaceError"
              @click="openAccount"
            >
              <template v-if="workspace?.account">
                <span
                  aria-hidden="true"
                  class="grid size-6 shrink-0 place-items-center rounded-full border border-border bg-background text-[10px] font-medium"
                  >{{ accountLabel.slice(0, 1).toUpperCase() }}</span
                >
                <span class="min-w-0 flex-1">
                  <span class="block truncate font-medium" :title="accountLabel">{{
                    accountLabel
                  }}</span>
                  <span
                    class="inline-flex max-w-full items-center gap-1 rounded-full bg-muted/60 px-1.5 text-[10px] leading-4"
                    :class="workspaceStateColor(workspace)"
                  >
                    <span aria-hidden="true" class="size-1.5 shrink-0 rounded-full bg-current" />{{
                      t(workspaceStateKey(workspace))
                    }}
                  </span>
                </span>
              </template>
              <template v-else>
                <PhUserCircle class="size-4" aria-hidden="true" />
                {{ t(canSignIn ? "workspace.signIn" : "nav.sync") }}
              </template>
            </button>
          </div>
        </aside>

        <div class="flex min-w-0 flex-1 flex-col bg-card">
          <div ref="contentRoot" class="min-h-0 flex-1">
            <PluginsManager
              v-if="section === 'plugins'"
              ref="pluginsManager"
              :key="pluginManagerKey"
              :active="active"
              :settings-plugin-id="pluginSettingsId"
            />
            <ScrollArea v-else class="sol-settings-content h-full">
              <div class="p-4">
                <div
                  v-if="conflict || saveError"
                  class="mb-4 flex items-center justify-between gap-3 py-2 text-xs"
                >
                  <span class="min-w-0 truncate text-destructive">
                    {{ conflict ? t("settings.conflict") : saveError }}
                  </span>
                  <Button v-if="conflict" variant="outline" size="sm" @click="reload">
                    {{ t("settings.reload") }}
                  </Button>
                </div>

                <div v-if="snapshot?.diagnostics.length" class="mb-4 space-y-2">
                  <p class="sol-settings-header text-xs font-medium">
                    {{ t("settings.diagnostics") }}
                  </p>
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
                  <AboutSettings v-else-if="section === 'about'" />
                  <KeepAlive>
                    <WorkspaceSettings
                      v-if="section === 'sync'"
                      v-model:status="workspace"
                      :last-account="lastAccount"
                      :load-error="workspaceError"
                      @login="openAccount"
                      @prepared="reviewPackage"
                      @manage-plugins="section = 'plugins'"
                    />
                  </KeepAlive>
                </template>
              </div>
            </ScrollArea>
          </div>
        </div>
      </div>
    </section>
    <WorkspaceLoginDialog
      v-model:open="loginOpen"
      @authenticated="workspace = $event"
      @closed="restoreLoginFocus"
    />
  </div>
</template>
