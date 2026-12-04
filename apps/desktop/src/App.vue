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
import PluginPanel from "@/components/PluginPanel.vue";
import SearchPanel from "@/components/SearchPanel.vue";
import Toaster from "@/components/Toaster.vue";
import WindowResizeHandles from "@/components/WindowResizeHandles.vue";
import { showToast, type ToastTone } from "@/composables/use-toast";
import { useSettings } from "@/composables/use-settings";
import { useWindowViewport } from "@/composables/use-window-viewport";
import { host, listenHost } from "@/lib/host";

const SettingsPanel = defineAsyncComponent(() =>
  import("@/components/SettingsPanel.vue").then((module) => module.default),
);
useWindowViewport();
const params = new URLSearchParams(window.location.hash.replace(/^#/, ""));
const detached = params.get("detached") === "1";
const pluginWindow = params.get("view") === "plugin";
const overlayWindow = params.get("overlay") === "1";
/** 只有真正的分离窗口提供拖动缩放；主窗口由宿主按内容控制尺寸。 */
const resizeHandles = detached && !overlayWindow;
const pluginSession = ref<PluginSessionInfo | null>(
  pluginWindow
    ? {
        sessionId: params.get("sessionId")!,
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
const sectionRequest = ref<{ section: "general" | "shortcuts" | "plugins" | "sync" | "about" }>();
const { snapshot, ensureLoaded } = useSettings();
const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);
const searchPanel = ref<InstanceType<typeof SearchPanel> | null>(null);
const pluginPanel = ref<{ focusHeaderIfAvailable(): void } | null>(null);
const settingsPanel = ref<{ focusSearch(): void } | null>(null);

/**
 * 原生窗口获得焦点后按当前视图补一次输入焦点。
 * show()/set_focus 与 DOM 聚焦是两条异步链路，窗口刚显示时 set_focus 可能还未生效，
 * 只在此时聚焦一次会偶尔丢失焦点；原生焦点事件是最终到达的信号。
 */
function focusActiveInput(): void {
  if (view.value === "search") searchPanel.value?.focusInput();
  else if (view.value === "plugin") pluginPanel.value?.focusHeaderIfAvailable();
  else settingsPanel.value?.focusSearch();
}

const unlisteners: UnlistenFn[] = [];
let focusTimer: ReturnType<typeof setTimeout> | undefined;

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
  const focusListener = getCurrentWindow().onFocusChanged?.(({ payload: focused }) => {
    if (focused) focusActiveInput();
  });
  if (focusListener) unlisteners.push(await focusListener);
  // 插件通过 ui.toast 发出的提示由宿主转发到插件所在窗口；之前没有监听者，
  // 导致开发者工具的成功/失败提示全部丢失，表现为点按钮“没反应”。
  unlisteners.push(
    await listenHost<{ message?: string; tone?: ToastTone }>("plugin:toast", (options) => {
      const message = options?.message;
      if (!message) return;
      showToast(message, options?.tone ?? "info");
    }),
  );
  if (pluginWindow) return;
  let receivedSection = false;
  unlisteners.push(
    await listenHost<{ pluginId?: string }>("nav:plugins", (request) => {
      pluginSettingsId.value = request?.pluginId ?? null;
      if (pluginSettingsId.value) pluginManagerKey.value++;
      sectionRequest.value = { section: "plugins" };
      openSettings();
    }),
    await listenHost<PluginSessionInfo>("nav:plugin", openPlugin),
    await listenHost<"general" | "shortcuts" | "plugins" | "sync" | "about">(
      "nav:settings-section",
      (section) => {
        receivedSection = true;
        sectionRequest.value = { section };
        openSettings();
      },
    ),
  );
  const section = await host.settingsSectionGet();
  if (section && !receivedSection) {
    sectionRequest.value = { section };
    openSettings();
  }
  if (detached) {
    unlisteners.push(
      await listenHost("window:shown", () => {
        settingsMounted.value = true;
      }),
    );
    if (await getCurrentWindow().isVisible()) settingsMounted.value = true;
    return;
  }
  unlisteners.push(
    await listenHost("nav:settings", openSettings),
    await listenHost("nav:search", showSearch),
  );
});

onBeforeUnmount(() => {
  if (focusTimer) clearTimeout(focusTimer);
  for (const unlisten of unlisteners) unlisten();
});
</script>

<template>
  <TooltipProvider>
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
