<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  watchEffect,
} from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { DEFAULT_SETTINGS, type PluginSessionInfo } from "@sol/core";
import { TooltipProvider } from "@sol/ui";
import { useSettings } from "@/composables/use-settings";
import { useWindowViewport } from "@/composables/use-window-viewport";
import { host, listenHost } from "@/lib/host";

const PluginPanel = defineAsyncComponent(() =>
  import("@/components/PluginPanel.vue").then((module) => module.default),
);
const SearchPanel = defineAsyncComponent(() =>
  import("@/components/SearchPanel.vue").then((module) => module.default),
);
const Toaster = defineAsyncComponent(() =>
  import("@/components/Toaster.vue").then((module) => module.default),
);
const WindowResizeHandles = defineAsyncComponent(() =>
  import("@/components/WindowResizeHandles.vue").then((module) => module.default),
);
const SettingsPanel = defineAsyncComponent(() =>
  import("@/components/SettingsPanel.vue").then((module) => module.default),
);
const ToastOverlayView = defineAsyncComponent(() =>
  import("@/components/ToastOverlayView.vue").then((module) => module.default),
);
const ConfirmWindowView = defineAsyncComponent(() =>
  import("@/components/ConfirmWindowView.vue").then((module) => module.default),
);
const params = new URLSearchParams(window.location.hash.replace(/^#/, ""));
const detached = params.get("detached") === "1";
const rawView = params.get("view");
const toastOverlayWindow = rawView === "toast";
const confirmDialogWindow = rawView === "confirm";
const utilityWindow = toastOverlayWindow || confirmDialogWindow;
const pluginWindow = rawView === "plugin";
const overlayWindow = params.get("overlay") === "1";
if (!utilityWindow) {
  useWindowViewport();
}
/** 只有真正的分离窗口提供拖动缩放；主窗口由宿主按内容控制尺寸。 */
const resizeHandles = detached && !overlayWindow;
const pluginSession = ref<PluginSessionInfo | null>(
  pluginWindow
    ? {
        sessionId: params.get("sessionId") ?? "",
        pluginId: "",
        name: "",
        iconUrl: "",
        presentation: "detached",
        detachable: false,
        behaviorAvailability: { autoDetach: false, launchAtStartup: false },
        subInput: null,
        header: "host",
        chrome: "host",
        title: "",
        insets: { top: 0, left: 0, right: 0, bottom: 0 },
      }
    : null,
);
const view = ref<"search" | "settings" | "plugin">(
  pluginWindow ? "plugin" : detached ? "settings" : "search",
);
const settingsMounted = ref(false);
const pluginSettingsId = ref<string | null>(null);
const pluginManagerKey = ref(0);
const sectionRequest = ref<{
  section: "general" | "shortcuts" | "plugins" | "schedules" | "sync" | "about";
}>();
const { snapshot, ensureLoaded } = useSettings();
const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);
const searchPanel = ref<{ focusInput(): void } | null>(null);
const pluginPanel = ref<{ focusHeaderIfAvailable(): void } | null>(null);
const settingsPanel = ref<{ focusSearch(): void } | null>(null);

/**
 * 原生窗口或当前 WebView 获得焦点后按当前视图补一次输入焦点。
 * show()/set_focus 与 DOM 聚焦是两条异步链路，且 Windows 多 WebView 分离后
 * Tauri 的 onFocusChanged 可能漏发；同时监听 DOM window focus 作为可靠兜底。
 */
function focusActiveInput(fromDomFocus = false): void {
  if (view.value === "search") {
    searchPanel.value?.focusInput();
  } else if (view.value === "plugin") {
    pluginPanel.value?.focusHeaderIfAvailable();
  } else if (
    !fromDomFocus ||
    (!document.querySelector('[data-slot="dialog-content"],[data-slot="alert-dialog-content"]') &&
      (!document.activeElement ||
        document.activeElement === document.body ||
        document.activeElement === document.documentElement))
  ) {
    settingsPanel.value?.focusSearch();
  }
}

const unlisteners: UnlistenFn[] = [];
let focusTimer: ReturnType<typeof setTimeout> | undefined;
let disposed = false;

function trackListener(unlisten: UnlistenFn): void {
  if (disposed) {
    unlisten();
    return;
  }
  unlisteners.push(unlisten);
}

watchEffect(() => {
  document.documentElement.dataset.animations = settings.value.animationsEnabled ? "on" : "off";
});

/** 主窗口视图由宿主导航状态机驱动，这里只切换渲染并补焦点。 */
function showSearch(): void {
  pluginSession.value = null;
  view.value = "search";
  void nextTick(() => {
    searchPanel.value?.focusInput();
    if (focusTimer) clearTimeout(focusTimer);
    focusTimer = setTimeout(() => searchPanel.value?.focusInput(), 60);
  });
}

function openSettings(): void {
  settingsMounted.value = true;
  view.value = "settings";
}

function openPlugin(session: PluginSessionInfo): void {
  pluginSession.value = session;
  view.value = "plugin";
}

onMounted(async () => {
  await ensureLoaded();
  if (disposed || utilityWindow) return;
  const focusListener = getCurrentWindow().onFocusChanged?.(({ payload: focused }) => {
    if (focused) focusActiveInput();
  });
  if (focusListener) {
    trackListener(await focusListener);
    if (disposed) return;
  }
  const handleWindowFocus = (): void => focusActiveInput(true);
  window.addEventListener("focus", handleWindowFocus);
  trackListener(() => window.removeEventListener("focus", handleWindowFocus));
  // 防止含 Alt 的全局快捷键（如 Alt+Space）唤起窗口后，松开 Alt 触发 Chromium 菜单焦点模式吞掉后续按键。
  const handleAltKeyup = (event: KeyboardEvent): void => {
    if (event.key === "Alt") event.preventDefault();
  };
  window.addEventListener("keyup", handleAltKeyup, true);
  trackListener(() => window.removeEventListener("keyup", handleAltKeyup, true));
  if (pluginWindow) return;
  let receivedSection = false;
  trackListener(
    await listenHost<{ pluginId?: string }>("nav:plugins", (request) => {
      pluginSettingsId.value = request?.pluginId ?? null;
      if (pluginSettingsId.value) pluginManagerKey.value++;
      sectionRequest.value = { section: "plugins" };
      openSettings();
    }),
  );
  if (disposed) return;
  trackListener(await listenHost<PluginSessionInfo>("nav:plugin", openPlugin));
  if (disposed) return;
  trackListener(
    await listenHost<"general" | "shortcuts" | "plugins" | "schedules" | "sync" | "about">(
      "nav:settings-section",
      (section) => {
        receivedSection = true;
        sectionRequest.value = { section };
        openSettings();
      },
    ),
  );
  if (disposed) return;
  const section = await host.settingsSectionGet();
  if (disposed) return;
  if (section && !receivedSection) {
    sectionRequest.value = { section };
    openSettings();
  }
  if (detached) {
    trackListener(
      await listenHost("window:shown", () => {
        settingsMounted.value = true;
      }),
    );
    if (disposed) return;
    if (await getCurrentWindow().isVisible()) {
      if (!disposed) settingsMounted.value = true;
    }
    return;
  }
  trackListener(await listenHost("nav:settings", openSettings));
  if (disposed) return;
  trackListener(await listenHost("nav:search", showSearch));
});

onBeforeUnmount(() => {
  disposed = true;
  if (focusTimer) clearTimeout(focusTimer);
  for (const unlisten of unlisteners) unlisten();
  unlisteners.length = 0;
});
</script>

<template>
  <ToastOverlayView v-if="toastOverlayWindow" />
  <ConfirmWindowView v-else-if="confirmDialogWindow" />
  <TooltipProvider v-else>
    <div class="relative h-full min-w-0 w-full overflow-hidden">
      <PluginPanel
        v-if="view === 'plugin' && pluginSession"
        ref="pluginPanel"
        :key="pluginSession.sessionId"
        :session="pluginSession"
      />
      <SearchPanel
        v-if="!detached"
        ref="searchPanel"
        v-show="view === 'search'"
        :active="view === 'search'"
        @open-settings="host.windowShowSettings()"
      />
      <SettingsPanel
        v-if="settingsMounted"
        ref="settingsPanel"
        v-show="view === 'settings'"
        :active="view === 'settings'"
        :detached="detached"
        :section-request="sectionRequest"
        :plugin-settings-id="pluginSettingsId"
        :plugin-manager-key="pluginManagerKey"
      />
      <WindowResizeHandles
        v-if="resizeHandles && (pluginSession?.chrome ?? 'host') === 'host' && view === 'plugin'"
      />
      <WindowResizeHandles v-else-if="resizeHandles && view !== 'plugin'" />
    </div>
    <Toaster />
  </TooltipProvider>
</template>
