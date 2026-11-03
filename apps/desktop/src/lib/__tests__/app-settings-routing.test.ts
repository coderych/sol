// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import SolApp from "@/App.vue";

vi.mock("@/composables/use-window-viewport", () => ({ useWindowViewport() {} }));

const mocks = vi.hoisted(() => ({
  showSettings: vi.fn().mockResolvedValue(undefined),
  hide: vi.fn().mockResolvedValue(undefined),
  sessionInfo: vi.fn(),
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
    pluginsSessionInfo: mocks.sessionInfo,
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
vi.mock("@/components/PluginPanel.vue", () => ({
  default: {
    props: ["session", "shell", "detached"],
    template:
      '<div data-plugin-panel :data-shell="shell" :data-detached="detached">{{ session.name }}</div>',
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

it("renders detached settings without requesting a plugin session or mounting a launcher", async () => {
  window.location.hash = "#view=settings&detached=1";
  mocks.sessionInfo.mockClear();
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let i = 0; i < 10; i++) await nextTick();
  await vi.waitFor(() =>
    expect(root!.querySelector('[data-settings-panel][data-detached="true"]')).not.toBeNull(),
  );
  expect(root.querySelector("[data-plugin-panel]")).toBeNull();
  expect(root.querySelector("button")).toBeNull();
  expect(mocks.sessionInfo).not.toHaveBeenCalled();
});

it("mounts a detached plugin shell without mounting another launcher", async () => {
  (window as any).__SOL_WINDOW__ = { view: "plugin", detached: true, session: "ps-test" };
  mocks.sessionInfo.mockResolvedValue({ sessionId: "ps-test", name: "测试插件", detached: true });
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let index = 0; index < 10; index += 1) await nextTick();
  expect(mocks.sessionInfo).toHaveBeenCalledWith("ps-test");
  expect(
    root.querySelector('[data-plugin-panel][data-shell="true"][data-detached="true"]'),
  ).not.toBeNull();
  expect(root.querySelector("button")).toBeNull();
  mocks.listeners.get("plugin:view-opened")!({ sessionId: "another-window", name: "其他窗口" });
  mocks.listeners.get("plugin:view-detached")!({ sessionId: "another-window", name: "其他窗口" });
  mocks.listeners.get("plugin:view-attached")!({ sessionId: "another-window", name: "其他窗口" });
  await nextTick();
  expect(root.textContent).toContain("测试插件");
  expect(root.textContent).not.toContain("其他窗口");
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

it("keeps an already detached plugin out of the launcher when reopened", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let index = 0; index < 10; index += 1) await nextTick();
  mocks.listeners.get("plugin:view-opened")!({ sessionId: "ps-test", detached: true });
  await nextTick();
  expect(root.querySelector("[data-plugin-panel]")).toBeNull();
  expect(mocks.hide).toHaveBeenCalledOnce();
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

it("does not clear the active plugin when another cached session closes", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  for (let index = 0; index < 10; index += 1) await nextTick();
  mocks.listeners.get("plugin:view-opened")!({
    sessionId: "active",
    name: "当前插件",
    detached: false,
  });
  await nextTick();
  mocks.listeners.get("plugin:view-closed")!("inactive");
  await nextTick();
  expect(root.querySelector("[data-plugin-panel]")?.textContent).toBe("当前插件");
});
