import { beforeEach, expect, it, vi } from "vite-plus/test";
import { nextTick } from "vue";
import { DEFAULT_SETTINGS, type HostSettingsSnapshot } from "@sol/core";

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  save: vi.fn(),
  reset: vi.fn(),
  theme: vi.fn(),
  language: vi.fn(),
  listeners: new Map<string, (value: unknown) => void>(),
  listen: vi.fn(),
  unlisten: vi.fn(),
  fail: false,
}));
vi.mock("@/lib/host", () => ({
  host: { settingsGet: mocks.get, settingsSave: mocks.save, settingsReset: mocks.reset },
  asHostError: (cause: unknown) => ({ code: "settings_io", message: String(cause) }),
  listenHost: mocks.listen,
}));
vi.mock("@/composables/use-theme", () => ({ setThemeMode: mocks.theme }));
vi.mock("@/composables/use-i18n", () => ({ setLanguage: mocks.language }));
const snapshot = (revision: number, theme: "light" | "dark" = "light"): HostSettingsSnapshot => ({
  value: { ...DEFAULT_SETTINGS, theme },
  revision,
  diagnostics: [],
  hotkey: { accelerator: "Shift+Space", registered: true, error: null },
});
const flush = async () => {
  for (let i = 0; i < 8; i++) await nextTick();
};
beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  mocks.fail = false;
  mocks.listeners.clear();
  mocks.get.mockResolvedValue(snapshot(1));
  mocks.listen.mockImplementation(async (event: string, handler: (value: unknown) => void) => {
    if (event === "hotkey:failed" && mocks.fail) {
      mocks.fail = false;
      throw Error("subscription failed");
    }
    mocks.listeners.set(event, handler);
    return mocks.unlisten;
  });
});

it("较新的广播快照不被迟到的初始加载覆盖", async () => {
  let finish!: (value: HostSettingsSnapshot) => void;
  mocks.get.mockImplementationOnce(
    () =>
      new Promise<HostSettingsSnapshot>((resolve) => {
        finish = resolve;
      }),
  );
  const { useSettings } = await import("../../composables/use-settings.js");
  const store = useSettings();
  const loading = store.ensureLoaded();
  await flush();
  mocks.listeners.get("settings:changed")!(snapshot(2, "dark"));
  finish(snapshot(1));
  await loading;
  expect(store.snapshot.value?.revision).toBe(2);
  expect(mocks.theme).toHaveBeenLastCalledWith("dark");
});

it("迟到的保存和重置响应不回退已确认的 revision", async () => {
  const { useSettings } = await import("../../composables/use-settings.js");
  const store = useSettings();
  await store.ensureLoaded();
  mocks.listeners.get("settings:changed")!(snapshot(4, "dark"));
  mocks.save.mockResolvedValue(snapshot(2));
  mocks.reset.mockResolvedValue(snapshot(3));
  await store.save({ ...DEFAULT_SETTINGS }, 1);
  await store.reset("theme", 2);
  expect(store.snapshot.value?.revision).toBe(4);
  expect(mocks.theme).toHaveBeenLastCalledWith("dark");
});

it("监听失败清理已注册部分并允许重新加载恢复", async () => {
  mocks.fail = true;
  const { useSettings } = await import("../../composables/use-settings.js");
  const store = useSettings();
  await store.ensureLoaded();
  expect(store.error.value?.message).toContain("subscription failed");
  expect(mocks.unlisten).toHaveBeenCalledOnce();
  await store.ensureLoaded();
  expect(store.error.value).toBeNull();
  expect(store.snapshot.value?.revision).toBe(1);
  expect(mocks.listen).toHaveBeenCalledTimes(4);
  mocks.listeners.get("hotkey:failed")!("occupied");
  expect(store.snapshot.value?.hotkey.registered).toBe(false);
});

it("部分监听失败前收到快照后仍重新注册完整监听", async () => {
  mocks.listen.mockImplementationOnce(async (event: string, handler: (value: unknown) => void) => {
    mocks.listeners.set(event, handler);
    handler(snapshot(2, "dark"));
    return mocks.unlisten;
  });
  mocks.fail = true;
  const { useSettings } = await import("../../composables/use-settings.js");
  const store = useSettings();
  await store.ensureLoaded();
  expect(store.snapshot.value?.revision).toBe(2);
  await store.ensureLoaded();
  expect(mocks.listen).toHaveBeenCalledTimes(4);
  expect(store.error.value).toBeNull();
  expect(store.snapshot.value?.revision).toBe(2);
});
