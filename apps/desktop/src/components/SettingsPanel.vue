<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch,
  type Component,
} from "vue";
import {
  PhClockCountdown as SchedulesIcon,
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

const WorkspaceSettings = defineAsyncComponent(() =>
  import("@/components/settings/WorkspaceSettings.vue").then((module) => module.default),
);
const WorkspaceLoginDialog = defineAsyncComponent(() =>
  import("@/components/settings/WorkspaceLoginDialog.vue").then((module) => module.default),
);
const AboutSettings = defineAsyncComponent(() =>
  import("@/components/settings/AboutSettings.vue").then((module) => module.default),
);
const ScheduleSettings = defineAsyncComponent(() =>
  import("@/components/settings/ScheduleSettings.vue").then((module) => module.default),
);
const PluginsManager = defineAsyncComponent(() =>
  import("@/components/PluginsManager.vue").then((module) => module.default),
);
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";
import { setThemeMode } from "@/composables/use-theme";
import { showToast } from "@/composables/use-toast";
import { asHostError, host, listenHost } from "@/lib/host";
import { matchesSettingsSection } from "@/lib/settings-search";
import { workspaceStateColor, workspaceStateKey, type WorkspaceStatus } from "@/lib/workspace";

type SectionId = "general" | "shortcuts" | "plugins" | "schedules" | "sync" | "about";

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
  if (!props.detached) {
    pinned.value = false;
    return;
  }
  try {
    pinned.value = await getCurrentWindow().isAlwaysOnTop();
  } catch {
    pinned.value = false;
  }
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
let baseValue: SolSettings | null = null;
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
  { id: "schedules", label: t("nav.schedules"), icon: SchedulesIcon },
  { id: "about", label: t("nav.about"), icon: AboutIcon },
]);
const visibleNav = computed(() => {
  const items = navItems.value.filter((item) => matchesSettingsSection(item.id, navSearch.value));
  if (navSearch.value.trim() && matchesSettingsSection("sync", navSearch.value)) {
    items.push({ id: "sync", label: t("nav.sync"), icon: PhUserCircle });
  }
  return items;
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
  const trigger = loginTrigger;
  loginTrigger = null;
  if (!props.active || loginOpen.value) return;
  const attempt = (remaining: number): void => {
    if (!props.active || loginOpen.value) return;
    const heading =
      workspace.value?.account &&
      contentRoot.value?.querySelector<HTMLElement>("#workspace-identity");
    if (heading) {
      heading.focus();
      return;
    }
    if (remaining > 0 && workspace.value?.account) {
      requestAnimationFrame(() => attempt(remaining - 1));
      return;
    }
    (trigger?.isConnected ? trigger : accountButton.value)?.focus();
  };
  void nextTick(() => attempt(8));
}

function syncFrom(next: HostSettingsSnapshot): void {
  // 页面也可能在广播之后收到旧保存/重置响应，草稿不能回退。
  const confirmed =
    snapshot.value && snapshot.value.revision > next.revision ? snapshot.value : next;
  const copied = copySettings(confirmed.value);
  Object.assign(draft, copied);
  baseValue = copySettings(confirmed.value);
  baseRevision.value = confirmed.revision;
  conflict.value = false;
  localEdited.value = false;
}

function tryMergeDisjoint(remote: SolSettings): boolean {
  if (!baseValue) return false;
  const keys = Object.keys(remote) as (keyof SolSettings)[];
  const remoteChanged: (keyof SolSettings)[] = [];
  for (const key of keys) {
    const baseJson = JSON.stringify(baseValue[key]);
    const localChanged = JSON.stringify(draft[key]) !== baseJson;
    const isRemoteChanged = JSON.stringify(remote[key]) !== baseJson;
    if (localChanged && isRemoteChanged) return false;
    if (isRemoteChanged) remoteChanged.push(key);
  }
  const cloned = copySettings(remote);
  for (const key of remoteChanged) {
    (draft as Record<keyof SolSettings, unknown>)[key] = cloned[key];
  }
  baseValue = copySettings(remote);
  return true;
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
      // 托盘或搜索页改动不相交的字段（如展示模式、置顶、开机自启）时自动合并，避免误报冲突。
      if (tryMergeDisjoint(next.value)) {
        baseRevision.value = next.revision;
        conflict.value = false;
        localEdited.value = JSON.stringify(draft) !== JSON.stringify(next.value);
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
    baseValue = snapshot.value ? copySettings(snapshot.value.value) : copySettings(transfer.value);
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

async function waitForSaveIdle(timeoutMs = 5000): Promise<void> {
  if (!saving.value || disposed) return;
  await new Promise<void>((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      stop();
      resolve();
    };
    const timer = setTimeout(finish, timeoutMs);
    const stop = watch(saving, (isSaving) => {
      if (!isSaving) finish();
    });
  });
}

async function migrate(target: "main" | "settings"): Promise<void> {
  if (migrating.value || !snapshot.value) return;
  migrating.value = true;
  clearTimeout(autoSaveTimer);
  saveError.value = null;
  try {
    if (saving.value) {
      await waitForSaveIdle();
      if (disposed) return;
    }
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
    baseValue = copySettings(next.value);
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
function trackListener(unlisten: UnlistenFn): void {
  if (disposed) {
    unlisten();
    return;
  }
  unlisteners.push(unlisten);
}
onMounted(async () => {
  try {
    const stop = await listenHost<WorkspaceStatus>("workspace:status", (next) => {
      workspace.value = next;
      workspaceError.value = "";
    });
    trackListener(stop);
    if (disposed) return;
  } catch {
    // Browser previews may have no native event channel.
  }
  try {
    const initial = await host.workspaceStatus();
    if (disposed) return;
    workspace.value ??= initial; // A status event may have arrived during the read.
  } catch (cause) {
    if (!disposed && !workspace.value) workspaceError.value = asHostError(cause).message;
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
  if (props.active && !props.detached) {
    void host.windowSetSize(900, 620).catch(() => undefined);
  }
  await store.ensureLoaded();
  if (disposed) return;
  if (snapshot.value) {
    syncFrom(snapshot.value);
  }
  await applyTransfer();
  if (disposed) return;
  const listeners = await Promise.all([
    listenHost("settings:attach-request", () => {
      if (props.detached) void attachToMain();
    }),
    listenHost("nav:settings", () => {
      if (!props.detached) void applyTransfer();
    }),
    listenHost("window:shown", () => {
      if (props.detached) {
        void applyTransfer();
        void syncPinned();
      }
      if (props.active) {
        focusSearch();
      }
    }),
    listenHost("window:hidden", () => {
      void host.hotkeySetRecording(false).catch(() => undefined);
    }),
  ]);
  for (const unlisten of listeners) {
    trackListener(unlisten);
  }
  if (disposed) return;
  if (props.detached) await syncPinned();
  if (disposed) return;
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
      class="sol-surface sol-window-frame settings-panel flex min-h-0 w-full flex-col overflow-hidden"
      :inert="migrating"
    >
      <AppHeader ref="header" />

      <div class="flex min-h-0 flex-1">
        <aside class="flex w-44 shrink-0 flex-col border-r border-sidebar-border bg-sidebar">
          <ScrollArea class="min-h-0 flex-1">
            <nav class="flex flex-col gap-0.5 p-2" :aria-label="t('nav.settingsTitle')">
              <button
                v-for="item in visibleNav"
                :key="item.id"
                type="button"
                class="relative flex items-center gap-2.5 rounded-lg border px-2.5 py-1.5 text-left text-[13px] transition-[background-color,border-color,color,box-shadow] duration-[110ms]"
                :class="
                  section === item.id
                    ? 'border-border bg-card font-medium text-foreground shadow-[var(--shadow-xs)]'
                    : 'border-transparent text-muted-foreground hover:bg-sidebar-accent hover:text-foreground'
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
          <div class="border-t border-sidebar-border p-2">
            <button
              ref="accountButton"
              type="button"
              class="flex h-8 w-full items-center gap-2 rounded-lg px-2 text-left text-xs transition-colors hover:bg-sidebar-accent"
              :class="{ 'text-muted-foreground hover:text-foreground': !workspace?.account }"
              :aria-haspopup="canSignIn ? 'dialog' : undefined"
              :aria-expanded="canSignIn ? loginOpen : undefined"
              :aria-current="!canSignIn && section === 'sync' ? 'page' : undefined"
              :disabled="!workspace && !workspaceError"
              @click="openAccount"
            >
              <template v-if="workspace?.account">
                <span class="min-w-0 flex-1 truncate font-medium" :title="accountLabel">{{
                  accountLabel
                }}</span>
                <span
                  role="img"
                  class="size-1.5 shrink-0 rounded-full bg-current"
                  :class="workspaceStateColor(workspace)"
                  :title="t(workspaceStateKey(workspace))"
                  :aria-label="t(workspaceStateKey(workspace))"
                />
              </template>
              <template v-else>
                <PhUserCircle class="size-4" aria-hidden="true" />
                {{ t(canSignIn ? "workspace.signIn" : "nav.sync") }}
              </template>
            </button>
          </div>
        </aside>

        <div class="flex min-w-0 flex-1 flex-col bg-background">
          <div ref="contentRoot" class="min-h-0 flex-1">
            <PluginsManager
              v-if="section === 'plugins'"
              ref="pluginsManager"
              :key="pluginManagerKey"
              :active="active"
              :settings-plugin-id="pluginSettingsId"
            />
            <ScrollArea v-else class="sol-settings-content h-full">
              <div class="mx-auto max-w-[680px] px-6 py-5">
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

                <template v-else-if="(visibleNav.length > 0 || section === 'sync') && snapshot">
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
                  <ScheduleSettings v-else-if="section === 'schedules'" />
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
