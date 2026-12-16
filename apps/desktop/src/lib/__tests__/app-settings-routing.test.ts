// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import SolApp from "@/App.vue";

vi.mock("@/composables/use-window-viewport", () => ({ useWindowViewport() {} }));

const mocks = vi.hoisted(() => ({
  showSettings: vi.fn().mockResolvedValue(undefined),
  hide: vi.fn().mockResolvedValue(undefined),
  searchFocus: vi.fn(),
  focusHandlers: [] as Array<(payload: boolean) => void>,
  visible: true,
  section: null as "shortcuts" | "about" | null,
  listeners: new Map<string, (payload?: any) => void>(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isVisible: async () => mocks.visible,
    onFocusChanged: async (handler: (event: { payload: boolean }) => void) => {
      mocks.focusHandlers.push((payload) => handler({ payload }));
      return () => {};
    },
  }),
}));

vi.mock("@/lib/host", () => ({
  host: {
    settingsSectionGet: async () => mocks.section,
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
    methods: { focusInput: mocks.searchFocus },
    template: "<button @click=\"$emit('open-settings')\">settings</button>",
  },
}));
vi.mock("@/components/SettingsPanel.vue", () => ({
  default: {
    props: ["detached", "sectionRequest"],
    template:
      '<div data-settings-panel :data-detached="detached" :data-section="sectionRequest?.section" />',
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
  mocks.searchFocus.mockClear();
  mocks.focusHandlers.length = 0;
  delete (window as any).__SOL_WINDOW__;
  window.location.hash = "";
  mocks.visible = true;
  mocks.section = null;
});

it("switches the rendered view from host navigation", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() => expect(mocks.listeners.has("nav:settings")).toBe(true));
  expect(root.querySelector("[data-settings-panel]")).toBeNull();

  mocks.listeners.get("nav:settings")!();
  await vi.waitFor(() => expect(root!.querySelector("[data-settings-panel]")).not.toBeNull());

  mocks.listeners.get("nav:search")!();
  await vi.waitFor(() =>
    expect((root!.querySelector("[data-settings-panel]") as HTMLElement).style.display).toBe(
      "none",
    ),
  );
  expect(root.querySelector("button")).not.toBeNull();
});

it("opens detached settings with the requested section", async () => {
  window.location.hash = "#view=settings&detached=1";
  mocks.section = "about";
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() =>
    expect(root!.querySelector("[data-settings-panel]")?.getAttribute("data-section")).toBe(
      "about",
    ),
  );
});

it("opens the requested tray section and allows repeating the same request", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() => expect(mocks.listeners.has("nav:settings-section")).toBe(true));
  for (const section of ["shortcuts", "about", "shortcuts"]) {
    mocks.listeners.get("nav:settings-section")!(section);
    await vi.waitFor(() =>
      expect(root!.querySelector("[data-settings-panel]")?.getAttribute("data-section")).toBe(
        section,
      ),
    );
  }
});

it("consumes the pending section when a detached window has not registered listeners yet", async () => {
  window.location.hash = "#view=settings&detached=1";
  mocks.section = "about";
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() =>
    expect(root!.querySelector("[data-settings-panel]")?.getAttribute("data-section")).toBe(
      "about",
    ),
  );
});

it("also opens embedded settings when the tray request arrives before startup listeners", async () => {
  mocks.section = "shortcuts";
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() =>
    expect(root!.querySelector("[data-settings-panel]")?.getAttribute("data-section")).toBe(
      "shortcuts",
    ),
  );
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

it("window focus restores the search input for the active view", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);
  await vi.waitFor(() => expect(mocks.focusHandlers.length).toBeGreaterThan(0));
  mocks.focusHandlers.at(-1)!(false);
  expect(mocks.searchFocus).not.toHaveBeenCalled();
  mocks.focusHandlers.at(-1)!(true);
  expect(mocks.searchFocus).toHaveBeenCalledTimes(1);
  // 即使原生 onFocusChanged 因多 WebView 状态异常未触发，DOM window focus 仍补回输入焦点。
  window.dispatchEvent(new Event("focus"));
  expect(mocks.searchFocus).toHaveBeenCalledTimes(2);
});
