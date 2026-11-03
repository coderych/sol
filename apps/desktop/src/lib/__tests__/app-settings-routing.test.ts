// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import SolApp from "@/App.vue";

vi.mock("@/composables/use-window-viewport", () => ({ useWindowViewport() {} }));

const mocks = vi.hoisted(() => ({
  showSettings: vi.fn().mockResolvedValue(undefined),
  hide: vi.fn().mockResolvedValue(undefined),
  visible: true,
  listeners: new Map<string, (payload?: any) => void>(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ isVisible: async () => mocks.visible }),
}));

vi.mock("@/lib/host", () => ({
  host: {
    windowShowSettings: mocks.showSettings,
    windowHide: mocks.hide,
  },
  listenHost: async (event: string, handler: (payload?: any) => void) => {
    mocks.listeners.set(event, handler);
    return () => mocks.listeners.delete(event);
  },
}));
vi.mock("@/composables/use-settings", async () => {
  const { ref } = await import("vue");
  return {
    useSettings: () => ({ snapshot: ref(null), ensureLoaded: async () => {} }),
  };
});
vi.mock("@/components/SearchPanel.vue", () => ({
  default: {
    emits: ["open-settings"],
    template: "<button @click=\"$emit('open-settings')\">settings</button>",
  },
}));
vi.mock("@/components/SettingsPanel.vue", () => ({
  default: {
    props: ["detached"],
    template: '<div data-settings-panel :data-detached="detached" />',
  },
}));
let app: App | undefined;
let root: HTMLDivElement | undefined;
afterEach(() => {
  app?.unmount();
  root?.remove();
  mocks.showSettings.mockClear();
  mocks.listeners.clear();
  mocks.hide.mockClear();
  delete (window as any).__SOL_WINDOW__;
  window.location.hash = "";
  mocks.visible = true;
});

it("renders detached settings without mounting a launcher", async () => {
  window.location.hash = "#view=settings&detached=1";
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let i = 0; i < 10; i++) await nextTick();
  await vi.waitFor(() =>
    expect(root!.querySelector('[data-settings-panel][data-detached="true"]')).not.toBeNull(),
  );
  expect(root.querySelector("button")).toBeNull();
});

it("does not mount hidden detached settings until that window is shown", async () => {
  window.location.hash = "#view=settings&detached=1";
  mocks.visible = false;
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let i = 0; i < 10; i++) await nextTick();
  expect(root.querySelector("[data-settings-panel]")).toBeNull();
  mocks.listeners.get("window:shown")!();
  await vi.waitFor(() =>
    expect(root!.querySelector('[data-settings-panel][data-detached="true"]')).not.toBeNull(),
  );
});

it("routes the settings button through the host and only embeds on native navigation", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let index = 0; index < 10; index += 1) await nextTick();

  await vi.waitFor(() => expect(root!.querySelector("button")).not.toBeNull());
  root.querySelector("button")!.click();
  await nextTick();
  expect(mocks.showSettings).toHaveBeenCalledOnce();
  // 分离模式由宿主显示独立窗口，不在主窗口重复挂载设置。
  expect(root.querySelector("[data-settings-panel]")).toBeNull();

  mocks.listeners.get("nav:settings")!();
  await nextTick();
  await vi.waitFor(() => expect(root!.querySelector("[data-settings-panel]")).not.toBeNull());
});
