<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
  watchEffect,
} from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { PluginSessionInfo } from "@sol/core";
import { DEFAULT_SETTINGS } from "@sol/core/schemas";
const SearchPanel = defineAsyncComponent(() =>
  import("@/components/SearchPanel.vue").then((module) => module.default),
);
const SettingsPanel = defineAsyncComponent(() =>
  import("@/components/SettingsPanel.vue").then((module) => module.default),
);
import PluginPanel from "@/components/PluginPanel.vue";
import { useSettings } from "@/composables/use-settings";
import { useWindowViewport } from "@/composables/use-window-viewport";
import { host, listenHost } from "@/lib/host";
import { returnToSearchDelay } from "@/lib/settings-time";

interface SolWindowBoot {
  view?: "search" | "settings" | "plugin";
  detached?: boolean;
  session?: string;
}

useWindowViewport();

const boot = (window as Window & { __SOL_WINDOW__?: SolWindowBoot }).__SOL_WINDOW__;
const params = new URLSearchParams(window.location.search);
const hashParams = new URLSearchParams(window.location.hash.replace(/^#/, ""));
const detached =
  boot?.detached === true || params.get("detached") === "1" || hashParams.get("detached") === "1";
const initialView = boot?.view ?? params.get("view") ?? hashParams.get("view");
const pluginShell = initialView === "plugin";
const sessionParam = boot?.session ?? params.get("session") ?? hashParams.get("session");
const view = ref<"search" | "settings" | "plugin">(
  initialView === "plugin"
    ? "plugin"
    : initialView === "settings" || detached
      ? "settings"
      : "search",
);
const settingsMounted = ref(view.value === "settings" && !detached);
const pluginSession = ref<PluginSessionInfo | null>(null);
const settingsSection = ref<"general" | "shortcuts" | "plugins" | "about">("general");
const { snapshot, ensureLoaded } = useSettings();
const unlisteners: UnlistenFn[] = [];

const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);
const searchActive = computed(() => !detached && !pluginSession.value && view.value === "search");
const settingsActive = computed(() => !pluginSession.value && view.value === "settings");
const pluginActive = computed(() => pluginSession.value !== null);

let returnTimer: ReturnType<typeof setTimeout> | undefined;

watchEffect(() => {
  document.documentElement.dataset.animations = settings.value.animationsEnabled ? "on" : "off";
});

function clearReturnTimer(): void {
  clearTimeout(returnTimer);
  returnTimer = undefined;
}

function backToSearch(): void {
  clearReturnTimer();
  view.value = "search";
}

/** 设置页随窗口隐藏后按偏好延迟回到搜索；从不返回时保留当前页面。 */
function handleWindowHidden(): void {
  if (detached || view.value !== "settings") {
    return;
  }
  const delay = returnToSearchDelay(settings.value.returnToSearch);
  if (delay === null) {
    return;
  }
  clearReturnTimer();
  if (delay === 0) {
    view.value = "search";
    return;
  }
  returnTimer = setTimeout(() => {
    returnTimer = undefined;
    view.value = "search";
  }, delay);
}

watch(view, (next) => {
  if (next === "settings") {
    settingsMounted.value = true;
  }
  if (next === "search") {
    clearReturnTimer();
  }
});

onMounted(async () => {
  await ensureLoaded();
  if (detached && !pluginShell) {
    unlisteners.push(
      await listenHost("window:shown", () => {
        settingsMounted.value = true;
      }),
    );
    if (await getCurrentWindow().isVisible()) settingsMounted.value = true;
    return;
  }
  if (pluginShell) {
    if (!sessionParam) {
      return;
    }
    try {
      pluginSession.value = await host.pluginsSessionInfo(sessionParam);
    } catch {
      pluginSession.value = null;
    }
    unlisteners.push(
      await listenHost<PluginSessionInfo>("plugin:view-opened", (session) => {
        if (session.sessionId === sessionParam) pluginSession.value = session;
      }),
      await listenHost<PluginSessionInfo>("plugin:view-detached", (session) => {
        if (session.sessionId === sessionParam) pluginSession.value = session;
      }),
      await listenHost<PluginSessionInfo>("plugin:view-attached", (session) => {
        if (session.sessionId === sessionParam) pluginSession.value = session;
      }),
      await listenHost<{ sessionId: string; options: PluginSessionInfo["subInput"] }>(
        "plugin:sub-input",
        ({ sessionId, options }) => {
          if (pluginSession.value?.sessionId === sessionId) {
            pluginSession.value = { ...pluginSession.value, subInput: options };
          }
        },
      ),
    );
    return;
  }
  if (!detached) {
    unlisteners.push(
      await listenHost("nav:settings", () => {
        clearReturnTimer();
        view.value = "settings";
      }),
      await listenHost("quick:open-settings", () => {
        clearReturnTimer();
        view.value = "settings";
      }),
      await listenHost("quick:toggle-settings", () => {
        if (view.value === "settings") {
          void host.windowHide();
          return;
        }
        clearReturnTimer();
        view.value = "settings";
      }),
      await listenHost<PluginSessionInfo>("plugin:view-opened", (session) => {
        clearReturnTimer();
        view.value = "search";
        if (session.presentation === "overlay") {
          pluginSession.value = null;
          void host.windowHide();
          return;
        }
        pluginSession.value = session.detached ? null : session;
        if (session.detached) {
          void host.windowHide();
        }
      }),
      await listenHost<PluginSessionInfo>("plugin:view-detached", () => {
        // 页面已迁移到独立窗口；主窗口回到搜索，避免叠出第二套 Header。
        pluginSession.value = null;
        view.value = "search";
        void host.windowHide();
      }),
      await listenHost<PluginSessionInfo>("plugin:view-attached", (session) => {
        pluginSession.value = session;
        view.value = "search";
        void host.windowShow();
      }),
      await listenHost<{ sessionId: string }>("plugin:view-complete", ({ sessionId }) => {
        if (pluginSession.value?.sessionId === sessionId) {
          void host.pluginsCloseView(sessionId).catch(() => undefined);
        }
      }),
      await listenHost<string>("plugin:view-closed", (sessionId) => {
        if (pluginSession.value && pluginSession.value.sessionId !== sessionId) return;
        pluginSession.value = null;
        view.value = "search";
        // 关闭内嵌/分离插件页后都回到可见的搜索框。
        void host.windowShow();
      }),
      await listenHost<{ sessionId: string; options: PluginSessionInfo["subInput"] }>(
        "plugin:sub-input",
        ({ sessionId, options }) => {
          if (pluginSession.value?.sessionId === sessionId) {
            pluginSession.value = { ...pluginSession.value, subInput: options };
          }
        },
      ),
      await listenHost<string>("plugins:open-settings", () => {
        settingsSection.value = "plugins";
        view.value = "settings";
      }),
    );
    unlisteners.push(await listenHost("nav:search", backToSearch));
    unlisteners.push(await listenHost("window:hidden", handleWindowHidden));
  }
});

onBeforeUnmount(() => {
  clearReturnTimer();
  for (const unlisten of unlisteners) {
    unlisten();
  }
});
</script>

<template>
  <div class="h-full min-w-0 w-full overflow-hidden">
    <SearchPanel
      v-if="!detached"
      v-show="view === 'search' && !pluginSession"
      :active="searchActive"
      @open-settings="host.windowShowSettings()"
    />
    <SettingsPanel
      v-if="settingsMounted && !pluginShell"
      v-show="view === 'settings' && !pluginSession"
      :active="settingsActive"
      :detached="detached"
      :initial-section="settingsSection"
      @back="backToSearch"
    />
    <PluginPanel
      v-if="pluginSession"
      :session="pluginSession"
      :detached="detached || pluginSession.detached"
      :active="detached || pluginActive"
      :shell="detached"
      @close="pluginSession = null"
    />
  </div>
</template>
