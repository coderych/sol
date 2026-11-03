<script setup lang="ts">
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watchEffect } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { DEFAULT_SETTINGS } from "@sol/core";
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
const view = ref<"search" | "settings">(detached ? "settings" : "search");
const settingsMounted = ref(false);
const sectionRequest = ref<{ section: "general" | "shortcuts" | "about" }>();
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
  if (detached || view.value !== "settings") return;
  const delay = returnToSearchDelay(settings.value.returnToSearch);
  if (delay === null) return;
  clearTimeout(returnTimer);
  if (delay === 0) backToSearch();
  else returnTimer = setTimeout(backToSearch, delay);
}

onMounted(async () => {
  await ensureLoaded();
  let receivedSection = false;
  unlisteners.push(
    await listenHost<"general" | "shortcuts" | "about">("nav:settings-section", (section) => {
      receivedSection = true;
      sectionRequest.value = { section };
      openSettings();
    }),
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
      @back="backToSearch"
    />
  </div>
</template>
