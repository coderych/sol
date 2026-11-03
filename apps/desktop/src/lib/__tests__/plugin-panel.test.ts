// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import PluginPanel from "../../components/PluginPanel.vue";

const mocks = vi.hoisted(() => ({
  bounds: vi.fn(),
  close: vi.fn().mockResolvedValue(undefined),
  resize: vi.fn().mockResolvedValue(undefined),
  menu: vi.fn().mockResolvedValue(undefined),
  observe: () => {},
}));
vi.mock("@/lib/host", () => ({
  asHostError: (error: unknown) => ({ message: String(error) }),
  host: {
    pluginsSetPanelBounds: mocks.bounds,
    pluginsCloseView: mocks.close,
    pluginsSubInput: vi.fn().mockResolvedValue(undefined),
    pluginsShowMenu: mocks.menu,
    windowSetSize: mocks.resize,
  },
}));
vi.mock("@/components/AppHeader.vue", () => ({
  default: {
    props: ["name", "contextLabel"],
    emits: ["menu"],
    methods: { focusSearch() {} },
    template: `<header>{{ name }} {{ contextLabel }}<button @click="$emit('menu', { x: 700, y: 60 })">open</button></header>`,
  },
}));

let app: App;
let root: HTMLDivElement;
let height: number;
const flush = async () => {
  for (let index = 0; index < 12; index += 1) await nextTick();
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  mocks.bounds.mockResolvedValue(undefined);
  height = 480;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        mocks.observe = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () =>
      ({
        left: 10,
        top: 66,
        width: 700,
        height,
      }) as DOMRect,
  );
  root = document.createElement("div");
  document.body.append(root);
});
afterEach(() => {
  app?.unmount();
  root.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

async function mount(detached = false) {
  app = createApp(PluginPanel, {
    active: true,
    detached,
    shell: detached,
    session: {
      sessionId: "ps-test",
      pluginId: "dev.test",
      commandId: "dev.test:view",
      name: "测试插件",
      commandName: "查看输入",
      iconUrl: null,
      detached,
      detachable: true,
      presentation: detached ? "detached" : "embedded",
      subInput: { value: "已有子输入", placeholder: "筛选" },
    },
  });
  app.mount(root);
  await flush();
}

it("opens a native popup menu without hiding or resizing the plugin content", async () => {
  await mount();
  mocks.bounds.mockClear();
  root.querySelectorAll("button")[0]!.click();
  await flush();
  expect(mocks.menu).toHaveBeenCalledWith("ps-test", 700, 60);
  expect(mocks.bounds).not.toHaveBeenCalled();
});

it("applies the latest height after an older native bounds request completes", async () => {
  let finish!: () => void;
  mocks.bounds.mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
  );
  await mount();
  height = 220;
  mocks.observe();
  height = 480;
  mocks.observe();
  expect(mocks.bounds).toHaveBeenCalledOnce();
  finish();
  await flush();
  expect(mocks.bounds).toHaveBeenLastCalledWith("ps-test", 10, 66, 700, 480, 0);
});

it("closes the plugin on Esc even when sub-input is populated", async () => {
  await mount();
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await flush();
  expect(mocks.close).toHaveBeenCalledWith("ps-test");
});

it("uses the actual surface radius and border for native corner clipping", async () => {
  await mount();
  const surface = root.querySelector<HTMLElement>(".sol-surface")!;
  surface.style.borderBottomLeftRadius = "14px";
  surface.style.borderLeftWidth = "1px";
  mocks.observe();
  await flush();
  expect(mocks.bounds).toHaveBeenLastCalledWith("ps-test", 10, 66, 700, 480, 13);
});

it("shows only the plugin name in the detached header", async () => {
  await mount(true);
  expect(root.querySelector("header")!.textContent).toContain("测试插件");
  expect(root.querySelector("header")!.textContent).not.toContain("查看输入");
  expect(mocks.resize).not.toHaveBeenCalled();
});

it("keeps native content inside fractional bounds so it cannot cover the window border", async () => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    left: 1.57,
    top: 57.57,
    width: 718,
    height: 500,
  } as DOMRect);
  await mount();
  expect(mocks.bounds).toHaveBeenLastCalledWith("ps-test", 2, 58, 717, 499, 0);
});

it("does not reopen or close the plugin while the native menu is active", async () => {
  let finish!: () => void;
  mocks.menu.mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
  );
  await mount();
  root.querySelector<HTMLButtonElement>("header button")!.click();
  await flush();
  root.querySelector<HTMLButtonElement>("header button")!.click();
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await flush();
  expect(mocks.menu).toHaveBeenCalledOnce();
  expect(mocks.close).not.toHaveBeenCalled();
  finish();
  await flush();
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await flush();
  expect(mocks.close).toHaveBeenCalledWith("ps-test");
});

it("can reopen the native menu after a popup failure", async () => {
  mocks.menu.mockRejectedValueOnce(new Error("无法显示系统菜单"));
  await mount();
  root.querySelector<HTMLButtonElement>("header button")!.click();
  await flush();
  expect(root.textContent).toContain("无法显示系统菜单");
  root.querySelector<HTMLButtonElement>("header button")!.click();
  await flush();
  expect(mocks.menu).toHaveBeenCalledTimes(2);
});
