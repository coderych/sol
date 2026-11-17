<script setup lang="ts">
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watchEffect } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { DEFAULT_SETTINGS, type PluginSessionInfo } from "@sol/core";
import PluginPanel from "@/components/PluginPanel.vue";
import SearchPanel from "@/components/SearchPanel.vue";
import { useSettings } from "@/composables/use-settings";
import { useWindowViewport } from "@/composables/use-window-viewport";
import { host, listenHost } from "@/lib/host";
import { returnToSearchDelay } from "@/lib/settings-time";

const SettingsPanel = defineAsyncComponent(() =>
  import("@/components/SettingsPanel.vue").then((module) => module.default),
);
useWindowViewport();
const params = new URLSearchParams(window.location.hash.replace(/^#/, ""));
const detached = params.get("detached") === "1";
const pluginWindow = params.get("view") === "plugin";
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
      }
    : null,
);
const view = ref<"search" | "settings" | "plugin">(
  pluginWindow ? "plugin" : detached ? "settings" : "search",
);
const settingsMounted = ref(false);
const pluginSettingsId = ref<string | null>(null);
const pluginManagerKey = ref(0);
const sectionRequest = ref<{ section: "general" | "shortcuts" | "plugins" | "about" }>();
const { snapshot, ensureLoaded } = useSettings();
const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);
const unlisteners: UnlistenFn[] = [];
let returnTimer: ReturnType<typeof setTimeout> | undefined;

watchEffect(() => {
  document.documentElement.dataset.animations = settings.value.animationsEnabled ? "on" : "off";
});

function backToSearch(): void {
  clearTimeout(returnTimer);
  view.value = "search";
}

function openSettings(): void {
  clearTimeout(returnTimer);
  settingsMounted.value = true;
  view.value = "settings";
}

function handleHidden(): void {
  if (detached || !["settings", "plugin"].includes(view.value)) return;
  const delay = returnToSearchDelay(settings.value.returnToSearch);
  if (delay === null) return;
  clearTimeout(returnTimer);
  const finish = () => {
    if (view.value === "plugin" && pluginSession.value)
      void host.pluginControl(pluginSession.value.sessionId, "close").catch(() => {});
    backToSearch();
  };
  if (delay === 0) finish();
  else returnTimer = setTimeout(finish, delay);
}

onMounted(async () => {
  await ensureLoaded();
  if (pluginWindow) return;
  let receivedSection = false;
  unlisteners.push(
    await listenHost<{ pluginId?: string }>("nav:plugins", (request) => {
      pluginSettingsId.value = request?.pluginId ?? null;
      if (pluginSettingsId.value) pluginManagerKey.value++;
      sectionRequest.value = { section: "plugins" };
      openSettings();
    }),
    await listenHost<PluginSessionInfo>("nav:plugin", (session) => {
      clearTimeout(returnTimer);
      pluginSession.value = session;
      view.value = "plugin";
    }),
    await listenHost<"general" | "shortcuts" | "plugins" | "about">(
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
    await listenHost("quick:open-settings", openSettings),
    await listenHost("quick:toggle-settings", () => {
      if (view.value === "settings") void host.windowHide();
      else openSettings();
    }),
    await listenHost("nav:search", backToSearch),
    await listenHost("window:hidden", handleHidden),
  );
});

onBeforeUnmount(() => {
  clearTimeout(returnTimer);
  for (const unlisten of unlisteners) unlisten();
});
</script>

<template>
  <div class="h-full min-w-0 w-full overflow-hidden">
    <PluginPanel
      v-if="view === 'plugin' && pluginSession"
      :key="pluginSession.sessionId"
      :session="pluginSession"
    />
    <SearchPanel
      v-if="!detached"
      v-show="view === 'search'"
      :active="view === 'search'"
      @open-settings="host.windowShowSettings()"
    />
    <SettingsPanel
      v-if="settingsMounted"
      v-show="view === 'settings'"
      :active="view === 'settings'"
      :detached="detached"
      :section-request="sectionRequest"
      :plugin-settings-id="pluginSettingsId"
      :plugin-manager-key="pluginManagerKey"
      @back="backToSearch"
    />
  </div>
</template>
