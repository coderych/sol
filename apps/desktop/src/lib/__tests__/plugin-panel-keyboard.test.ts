// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import type { PluginSessionInfo } from "@sol/core";
import {
  EDITABLE_SELECTOR,
  handlePluginPanelKey,
  type PluginPanelKeyEventLike,
  type PluginPanelKeyHandlers,
} from "../plugin-panel-keyboard.js";
import PluginPanel from "../../components/PluginPanel.vue";

const mocks = vi.hoisted(() => {
  const listeners = new Map<string, (payload: unknown) => void>();
  const build = (overrides: Record<string, unknown> = {}) => ({
    sessionId: "s1",
    pluginId: "demo",
    name: "Demo",
    iconUrl: "",
    presentation: "detached",
    detachable: false,
    attachable: true,
    escapeEnabled: true,
    behaviorAvailability: { autoDetach: false, launchAtStartup: false },
    subInput: { value: "seed", placeholder: "Search" },
    ...overrides,
  });
  return {
    listeners,
    build,
    pluginSession: vi.fn(),
    pluginShellReady: vi.fn(),
    pluginControl: vi.fn(),
    pluginBounds: vi.fn(),
    windowSetSize: vi.fn(),
    notifyError: vi.fn(),
    unlisten: vi.fn(),
    isMaximized: vi.fn(),
    onResized: vi.fn(),
    windowMinimize: vi.fn(),
  };
});

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "plugin-window-s1",
    listen: async (event: string, handler: (message: { payload: unknown }) => void) => {
      mocks.listeners.set(event, (payload) => handler({ payload }));
      return mocks.unlisten;
    },
    isMaximized: mocks.isMaximized,
    onResized: mocks.onResized,
    minimize: mocks.windowMinimize,
    toggleMaximize: vi.fn(),
  }),
}));

vi.mock("@/lib/host", () => ({
  host: {
    pluginSession: mocks.pluginSession,
    pluginShellReady: mocks.pluginShellReady,
    pluginControl: mocks.pluginControl,
    pluginBounds: mocks.pluginBounds,
    windowSetSize: mocks.windowSetSize,
    notifyError: mocks.notifyError,
  },
  listenHost: async (event: string, handler: (payload: unknown) => void) => {
    mocks.listeners.set(event, handler);
    return mocks.unlisten;
  },
  asHostError: (error: unknown) => ({ code: "unknown", message: String(error), detail: null }),
}));

vi.mock("@/composables/use-i18n", () => ({ useI18n: () => ({ t: (key: string) => key }) }));
vi.mock("@/components/EntityIcon.vue", () => ({ default: { render: () => null } }));

function keyEvent(partial: Partial<PluginPanelKeyEventLike> = {}): PluginPanelKeyEventLike {
  return {
    key: "",
    keyCode: 0,
    isComposing: false,
    defaultPrevented: false,
    repeat: false,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    target: null,
    preventDefault: () => {},
    ...partial,
  };
}

function keyHandlers(partial: Partial<PluginPanelKeyHandlers> = {}): PluginPanelKeyHandlers {
  return {
    hasSubInput: () => true,
    draft: () => "draft",
    navigate: vi.fn(),
    submit: vi.fn(),
    insertText: vi.fn(),
    deleteBackward: vi.fn(),
    focusSearch: vi.fn(),
    ...partial,
  };
}

describe("handlePluginPanelKey", () => {
  it("uses the draft, not the session value, for navigation and submission", () => {
    const handlers = keyHandlers();
    const event = keyEvent({ key: "ArrowDown" });

    expect(handlePluginPanelKey(event, handlers)).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(handlers.navigate).toHaveBeenLastCalledWith("down", "draft");

    handlePluginPanelKey(keyEvent({ key: "Enter" }), handlers);
    expect(handlers.submit).toHaveBeenLastCalledWith("draft");
    expect(handlers.insertText).not.toHaveBeenCalled();
  });

  it("routes printable text and deletion to the header helpers", () => {
    const handlers = keyHandlers();
    const prevented = keyEvent({ key: "z", preventDefault: vi.fn() });
    handlePluginPanelKey(prevented, handlers);
    expect(handlers.insertText).toHaveBeenLastCalledWith("z");
    expect(prevented.preventDefault).toHaveBeenCalled();

    handlePluginPanelKey(keyEvent({ key: "Backspace" }), handlers);
    expect(handlers.deleteBackward).toHaveBeenCalledOnce();

    handlePluginPanelKey(keyEvent({ key: "Process" }), handlers);
    expect(handlers.focusSearch).toHaveBeenCalledOnce();
  });

  it("leaves keys from editable and interactive targets to the element", () => {
    const handlers = keyHandlers();
    const editable = { closest: () => ({}) } as unknown as Element;
    const interactive = {
      closest: (selector: string) => (selector.includes("button") ? ({} as Element) : null),
    } as unknown as Element;

    expect(
      handlePluginPanelKey(keyEvent({ key: "ArrowDown", target: editable }), handlers),
    ).toEqual({ type: "none" });
    expect(handlers.navigate).not.toHaveBeenCalled();

    expect(handlePluginPanelKey(keyEvent({ key: "Enter", target: interactive }), handlers)).toEqual(
      {
        type: "none",
      },
    );
    expect(handlers.submit).not.toHaveBeenCalled();

    // 方向键落在按钮上仍用于结果导航。
    expect(
      handlePluginPanelKey(keyEvent({ key: "ArrowUp", target: interactive }), handlers),
    ).toEqual({ type: "navigate", direction: "up" });
    expect(handlers.navigate).toHaveBeenLastCalledWith("up", "draft");
  });

  it("does not route text, deletion or focus when no subinput exists", () => {
    const handlers = keyHandlers({ hasSubInput: () => false });
    for (const key of ["a", " ", "Backspace", "Delete", "Enter"]) {
      expect(handlePluginPanelKey(keyEvent({ key }), handlers)).toEqual({ type: "none" });
    }
    expect(handlers.insertText).not.toHaveBeenCalled();
    expect(handlers.deleteBackward).not.toHaveBeenCalled();
    expect(handlers.submit).not.toHaveBeenCalled();
  });

  it("contenteditable=false 不算可编辑目标，contenteditable=true 仍保留原生行为", () => {
    const handlers = keyHandlers();
    const readonly = document.createElement("div");
    readonly.setAttribute("contenteditable", "false");
    const editable = document.createElement("div");
    editable.setAttribute("contenteditable", "true");

    expect(readonly.matches(EDITABLE_SELECTOR)).toBe(false);
    expect(editable.matches(EDITABLE_SELECTOR)).toBe(true);
    expect(handlePluginPanelKey(keyEvent({ key: "z", target: readonly }), handlers)).toEqual({
      type: "text",
      text: "z",
    });
    expect(handlePluginPanelKey(keyEvent({ key: "z", target: editable }), handlers)).toEqual({
      type: "none",
    });
  });

  it("ignores IME, consumed and modifier-only keys", () => {
    const handlers = keyHandlers();
    expect(handlePluginPanelKey(keyEvent({ key: "a", isComposing: true }), handlers)).toEqual({
      type: "none",
    });
    expect(handlePluginPanelKey(keyEvent({ key: "a", defaultPrevented: true }), handlers)).toEqual({
      type: "none",
    });
    expect(handlePluginPanelKey(keyEvent({ key: "a", ctrlKey: true }), handlers)).toEqual({
      type: "none",
    });
    expect(handlers.insertText).not.toHaveBeenCalled();
  });
});

let app: App | undefined;
const roots: HTMLDivElement[] = [];

function subInputCalls(): unknown[][] {
  return mocks.pluginControl.mock.calls.filter((call) => call[1] === "sub-input");
}

async function mountPanel(overrides: Record<string, unknown> = {}) {
  const session = mocks.build(overrides) as unknown as PluginSessionInfo;
  mocks.pluginSession.mockResolvedValue(session);
  const root = document.createElement("div");
  document.body.append(root);
  roots.push(root);
  app = createApp(PluginPanel, { session });
  app.mount(root);
  await vi.waitFor(() => expect(mocks.listeners.has("plugin:header")).toBe(true));
  await nextTick();
  return root;
}

function press(target: Element | Document, init: KeyboardEventInit): KeyboardEvent {
  const event = new KeyboardEvent("keydown", {
    bubbles: true,
    cancelable: true,
    ...init,
  });
  target.dispatchEvent(event);
  return event;
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.isMaximized.mockResolvedValue(false);
  mocks.onResized.mockResolvedValue(mocks.unlisten);
  mocks.windowMinimize.mockResolvedValue(undefined);
  mocks.pluginShellReady.mockResolvedValue(undefined);
  mocks.pluginControl.mockResolvedValue(undefined);
  mocks.pluginBounds.mockResolvedValue(undefined);
  mocks.windowSetSize.mockResolvedValue(undefined);
  mocks.notifyError.mockResolvedValue(undefined);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  for (const root of roots) root.remove();
  roots.length = 0;
  vi.unstubAllGlobals();
});

describe("PluginPanel 窗口级按键", () => {
  it("外壳页挂载 Header 后才通知宿主显示分离窗口", async () => {
    await mountPanel();
    expect(mocks.pluginShellReady).toHaveBeenCalledWith("s1");
  });

  it("Header ESC 在面板初始化完成前也能返回", async () => {
    let finishSession!: (session: unknown) => void;
    mocks.pluginSession.mockImplementationOnce(
      () => new Promise((resolve) => (finishSession = resolve)),
    );
    const mounted = mountPanel();
    press(roots.at(-1)!.querySelector("input")!, { key: "Escape" });
    const calls = [...mocks.pluginControl.mock.calls];
    finishSession(mocks.build());
    await mounted;
    expect(calls).toContainEqual(["s1", "default-action", { action: "escape", source: "header" }]);
  });

  it("Header ESC 由宿主处理，避免插件的旧关闭逻辑抢先返回搜索", async () => {
    const root = await mountPanel();
    const input = root.querySelector("input")!;
    input.focus();
    press(input, { key: "Escape" });
    expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "default-action", {
      action: "escape",
      source: "header",
    });
    expect(mocks.pluginControl.mock.calls.filter((call) => call[1] === "header-key")).toEqual([]);

    mocks.pluginControl.mockClear();
    mocks.listeners.get("plugin:header")!(mocks.build({ escapeEnabled: false }));
    await nextTick();
    press(input, { key: "Escape" });
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "escape");
    expect(mocks.pluginControl.mock.calls.filter((call) => call[1] === "default-action")).toEqual(
      [],
    );
    expect(mocks.pluginControl).toHaveBeenCalledWith(
      "s1",
      "header-key",
      expect.objectContaining({ key: "Escape" }),
    );
  });

  it("Header 的 Ctrl/Cmd+D 走可取消的默认动作，按钮分离仍直接执行", async () => {
    const root = await mountPanel();
    const input = root.querySelector("input")!;
    for (const modifiers of [{ ctrlKey: true }, { metaKey: true }])
      press(input, { key: "d", ...modifiers });
    expect(mocks.pluginControl.mock.calls.filter((call) => call[1] === "default-action")).toEqual([
      ["s1", "default-action", { action: "toggleDetached", source: "header" }],
      ["s1", "default-action", { action: "toggleDetached", source: "header" }],
    ]);
    expect(mocks.pluginControl.mock.calls.filter((call) => call[1] === "header-key")).toEqual([]);
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "attach");
    root.querySelector<HTMLButtonElement>('[aria-label="header.attach"]')!.click();
    expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "attach");
  });

  it("标题栏返回请求退栈，保留显式关闭的语义", async () => {
    const root = await mountPanel({ presentation: "embedded", attachable: false });
    root.querySelector<HTMLButtonElement>('[aria-label="header.closeContext"]')!.click();
    expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "back");
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "close");
  });

  it("面板卸载后，未完成的初始化不能再次显示内容", async () => {
    let finishSize!: () => void;
    mocks.windowSetSize.mockImplementationOnce(
      () => new Promise<void>((resolve) => (finishSize = resolve)),
    );
    await mountPanel({ presentation: "embedded", attachable: false });
    await vi.waitFor(() => expect(mocks.windowSetSize).toHaveBeenCalledOnce());
    app!.unmount();
    app = undefined;
    finishSize();
    await nextTick();
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "visibility", true);
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "visibility", false);
  });

  it("插件声明窗口尺寸后，嵌入外壳按新尺寸重新应用", async () => {
    await mountPanel({ presentation: "embedded", attachable: false });
    mocks.windowSetSize.mockClear();
    mocks.listeners.get("plugin:window-size")!({
      sessionId: "s1",
      width: 880,
      height: 720,
    });
    await nextTick();
    expect(mocks.windowSetSize).toHaveBeenCalledWith(880, 720, false, false);
  });

  it("尺寸声明后重新上报子 WebView 边界，避免窗口变高后内容区留白", async () => {
    const rect = {
      x: 0,
      y: 56,
      width: 840,
      height: 642,
      top: 56,
      left: 0,
      right: 840,
      bottom: 698,
      toJSON: () => ({}),
    } as DOMRect;
    const spy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(rect);
    try {
      await mountPanel({ presentation: "embedded", attachable: false });
      mocks.pluginBounds.mockClear();
      mocks.listeners.get("plugin:window-size")!({
        sessionId: "s1",
        width: 840,
        height: 698,
      });
      await vi.waitFor(() => expect(mocks.pluginBounds).toHaveBeenCalled());
      expect(mocks.pluginBounds).toHaveBeenCalledWith(
        "s1",
        expect.objectContaining({ height: expect.any(Number) }),
      );
    } finally {
      spy.mockRestore();
    }
  });

  it("分离窗口收到尺寸声明时不改主窗口尺寸，也不响应其他会话", async () => {
    await mountPanel({ presentation: "detached" });
    mocks.windowSetSize.mockClear();
    mocks.listeners.get("plugin:window-size")!({
      sessionId: "s1",
      width: 880,
      height: 720,
    });
    mocks.listeners.get("plugin:window-size")!({
      sessionId: "other",
      width: 900,
      height: 700,
    });
    await nextTick();
    expect(mocks.windowSetSize).not.toHaveBeenCalled();
  });

  it("Header 按钮上按 ArrowDown 用草稿值发起导航并阻止默认行为", async () => {
    const root = await mountPanel();
    const button = root.querySelector<HTMLButtonElement>('[aria-label="header.attach"]')!;
    button.focus();
    const event = press(button, { key: "ArrowDown" });
    expect(event.defaultPrevented).toBe(true);
    expect(subInputCalls()).toEqual([
      ["s1", "sub-input", { value: "seed", event: "navigate", direction: "down" }],
    ]);
  });

  it("Header 空白区按可打印键把字符并入 subinput 草稿并触发变更", async () => {
    const root = await mountPanel();
    const header = root.querySelector("header")!;
    const event = press(header, { key: "a" });
    expect(event.defaultPrevented).toBe(true);
    const input = root.querySelector("input")!;
    expect(input.value).toBe("seeda");
    expect(input.selectionStart).toBe(5);
    expect(subInputCalls()).toEqual([["s1", "sub-input", { value: "seeda", event: "change" }]]);
  });

  it("Backspace 在 Header 上删除末字符并同步草稿", async () => {
    const root = await mountPanel();
    const header = root.querySelector("header")!;
    press(header, { key: "Backspace" });
    expect((root.querySelector("input") as HTMLInputElement).value).toBe("see");
    expect(subInputCalls()).toEqual([["s1", "sub-input", { value: "see", event: "change" }]]);
  });

  it("subinput 自身的按键不被窗口级监听重复处理", async () => {
    const root = await mountPanel();
    const input = root.querySelector("input")!;
    input.focus();
    press(input, { key: "ArrowDown" });
    // 只有 AppHeader 的导航转发一次；窗口级监听因 targetEditable 直接跳过。
    expect(subInputCalls()).toEqual([
      ["s1", "sub-input", { value: "seed", event: "navigate", direction: "down" }],
    ]);
  });

  it("导航使用乐观草稿而不是尚未回传的会话值", async () => {
    const root = await mountPanel({ subInput: { value: "", placeholder: "Search" } });
    const header = root.querySelector("header")!;
    const input = root.querySelector("input") as HTMLInputElement;
    press(header, { key: "x" });
    press(header, { key: "y" });
    // 插件尚未回传 plugin:header，导航仍必须带上刚输入的草稿。
    expect(input.value).toBe("xy");
    press(header, { key: "ArrowUp" });
    expect(subInputCalls().at(-1)).toEqual([
      "s1",
      "sub-input",
      { value: "xy", event: "navigate", direction: "up" },
    ]);
  });

  it("subinput 内的方向键导航也使用草稿而不是会话值", async () => {
    const root = await mountPanel({ subInput: { value: "", placeholder: "Search" } });
    const input = root.querySelector("input") as HTMLInputElement;
    input.focus();
    input.value = "ab";
    input.dispatchEvent(new Event("input"));
    press(input, { key: "ArrowDown" });
    expect(subInputCalls().at(-1)).toEqual([
      "s1",
      "sub-input",
      { value: "ab", event: "navigate", direction: "down" },
    ]);
  });

  it("没有 subinput 时字符、删除与聚焦都不产生 sub-input 消息", async () => {
    const root = await mountPanel({ subInput: null });
    const header = root.querySelector("header")!;
    for (const key of ["a", "Backspace", "Process"]) press(header, { key });
    expect(subInputCalls()).toEqual([]);
  });

  it("header 为 none 时没有 subinput，字符、删除与提交不产生 sub-input 消息", async () => {
    const root = await mountPanel({ header: "none" });
    expect(root.querySelector("header")).toBeNull();
    const content = root.querySelector('[data-slot="plugin-content"]')!;
    for (const key of ["a", "Backspace", "Enter"]) press(content, { key });
    expect(subInputCalls()).toEqual([]);
  });

  it("保留 Ctrl+D 与 Escape 行为", async () => {
    await mountPanel();
    press(document.body, { key: "d", ctrlKey: true });
    expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "default-action", {
      action: "toggleDetached",
      source: "header",
    });
    press(document.body, { key: "Escape" });
    expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "default-action", {
      action: "escape",
      source: "header",
    });
  });

  it("分离窗口的关闭按钮只收起窗口，保留会话与分离状态", async () => {
    const root = await mountPanel();
    root.querySelector<HTMLButtonElement>('[aria-label="window.close"]')!.click();
    await vi.waitFor(() => expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "hide"));
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "attach");
    expect(mocks.pluginControl).not.toHaveBeenCalledWith("s1", "close");
  });

  it("分离窗口的最小化统一交给宿主处理", async () => {
    const root = await mountPanel();
    root.querySelector<HTMLButtonElement>('[aria-label="window.minimize"]')!.click();
    await vi.waitFor(() => expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "minimize"));
    expect(mocks.windowMinimize).not.toHaveBeenCalled();
  });

  it("插件设置页的关闭按钮仍结束该页面会话", async () => {
    const root = await mountPanel({ presentation: "settings", attachable: false });
    root.querySelector<HTMLButtonElement>('[aria-label="window.close"]')!.click();
    await vi.waitFor(() => expect(mocks.pluginControl).toHaveBeenCalledWith("s1", "close"));
  });

  it("plugin:focus-sub-input 与 window:shown 在存在 subinput 时聚焦 header", async () => {
    const root = await mountPanel();
    const input = root.querySelector("input") as HTMLInputElement;
    (document.activeElement as HTMLElement | null)?.blur?.();
    mocks.listeners.get("plugin:focus-sub-input")!(undefined);
    await nextTick();
    await nextTick();
    expect(document.activeElement).toBe(input);

    input.blur();
    mocks.listeners.get("window:shown")!(undefined);
    await nextTick();
    await nextTick();
    expect(document.activeElement).toBe(input);
  });

  it("插件通过 setSubInput({ focus: true }) 请求内容焦点后不再抢焦点", async () => {
    const root = await mountPanel({
      subInput: { value: "", placeholder: "Search", focus: true },
    });
    const input = root.querySelector("input") as HTMLInputElement;
    input.blur();
    mocks.listeners.get("window:shown")!(undefined);
    await nextTick();
    await nextTick();
    expect(document.activeElement).not.toBe(input);
  });
});
