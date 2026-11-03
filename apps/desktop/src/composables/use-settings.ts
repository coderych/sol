import { ref, shallowRef } from "vue";
import type { HostErrorPayload, HostSettingsSnapshot, SolSettings } from "@sol/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { asHostError, host, listenHost } from "@/lib/host";
import { setLanguage } from "@/composables/use-i18n";
import { setThemeMode } from "@/composables/use-theme";

const snapshot = shallowRef<HostSettingsSnapshot | null>(null);
const loading = ref(false);
const error = ref<HostErrorPayload | null>(null);
let listenersReady = false;
let listenerSetup: Promise<void> | null = null;

function applySnapshot(next: HostSettingsSnapshot): void {
  // 广播可能早于 invoke 返回，不能让旧响应回退宿主已确认的状态。
  if (snapshot.value && next.revision < snapshot.value.revision) return;
  snapshot.value = next;
  setThemeMode(next.value.theme);
  setLanguage(next.value.language);
}

function hotkeyFailed(message: string): void {
  if (!snapshot.value) return;
  snapshot.value = {
    ...snapshot.value,
    hotkey: { ...snapshot.value.hotkey, registered: false, error: message },
  };
}

async function registerListeners(): Promise<void> {
  const attached: UnlistenFn[] = [];
  try {
    attached.push(await listenHost<HostSettingsSnapshot>("settings:changed", applySnapshot));
    attached.push(await listenHost<string>("hotkey:failed", hotkeyFailed));
    listenersReady = true;
  } catch (cause) {
    attached.forEach((unlisten) => unlisten());
    throw cause;
  }
}

function attachListeners(): Promise<void> {
  if (listenersReady) return Promise.resolve();
  listenerSetup ??= registerListeners().finally(() => {
    listenerSetup = null;
  });
  return listenerSetup;
}

let loadPromise: Promise<void> | null = null;

export function useSettings() {
  async function load(): Promise<void> {
    loading.value = true;
    error.value = null;
    try {
      await attachListeners();
      const next = await host.settingsGet();
      applySnapshot(next);
    } catch (cause) {
      error.value = asHostError(cause);
    } finally {
      loading.value = false;
    }
  }

  function ensureLoaded(): Promise<void> {
    if (snapshot.value && listenersReady) {
      return Promise.resolve();
    }
    loadPromise ??= load().finally(() => {
      loadPromise = null;
    });
    return loadPromise;
  }

  async function save(value: SolSettings, expectedRevision: number): Promise<HostSettingsSnapshot> {
    const next = await host.settingsSave({ value, expectedRevision });
    applySnapshot(next);
    return next;
  }

  async function reset(scope: string, expectedRevision: number): Promise<HostSettingsSnapshot> {
    const next = await host.settingsReset(scope, expectedRevision);
    applySnapshot(next);
    return next;
  }

  return { snapshot, loading, error, load, ensureLoaded, save, reset };
}

export function settingsLanguage(): "zh-CN" | "en-US" {
  return snapshot.value?.value.language ?? "zh-CN";
}

export type { UnlistenFn };
