// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { computed, createApp, h, nextTick, type App } from "vue";
import { registerHeaderContext, type HeaderContext } from "../header-context.js";
import AppHeader from "../../components/AppHeader.vue";

const mocks = vi.hoisted(() => ({
  isMaximized: vi.fn(),
  onResized: vi.fn(),
  unlisten: vi.fn(),
  action: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => mocks }));
vi.mock("@/composables/use-i18n", () => ({ useI18n: () => ({ t: (key: string) => key }) }));
vi.mock("@/components/EntityIcon.vue", () => ({ default: { render: () => null } }));

function context(partial: Partial<HeaderContext> = {}): HeaderContext {
  return {
    name: "Settings",
    iconUrl: null,
    presentation: "detached",
    subInput: { value: "", placeholder: "Search" },
    actions: [{ id: "attach", label: "header.attach", icon: "attach" }],
    ...partial,
  };
}

let app: App;
let root: HTMLDivElement;
const maximizeButton = () =>
  root.querySelector<HTMLButtonElement>(".sol-window-controls button:nth-child(2)")!;

beforeEach(() => {
  vi.clearAllMocks();
  mocks.isMaximized.mockResolvedValue(false);
  mocks.onResized.mockResolvedValue(mocks.unlisten);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(AppHeader, {
    context: context(),
    onAction: (id: string) => mocks.action(id.replace("window:", "")),
  });
});

afterEach(() => {
  app.unmount();
  root.remove();
  vi.unstubAllGlobals();
});

describe("window controls", () => {
  it("上下文独立控制搜索框，IME 完成只派发一次，不误提交", async () => {
    const subInput = vi.fn();
    app = createApp(AppHeader, {
      context: context({ presentation: "embedded" }),
      onSubInput: subInput,
    });
    app.mount(root);
    const input = root.querySelector("input")!;
    input.dispatchEvent(new Event("compositionstart"));
    input.value = "中文";
    input.dispatchEvent(new Event("input"));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true }));
    expect(subInput).not.toHaveBeenCalled();
    input.dispatchEvent(new Event("compositionend"));
    input.dispatchEvent(new Event("input"));
    expect(subInput.mock.calls).toEqual([["中文", false]]);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
    expect(subInput).toHaveBeenLastCalledWith("中文", true);
  });

  it("Header 聚焦时方向键转发导航，左右保留文本中部的光标移动", async () => {
    root.innerHTML = "";
    const navigate = vi.fn();
    app = createApp({
      setup() {
        const ctx = computed(() =>
          context({
            presentation: "embedded",
            subInput: { value: "hello", placeholder: "Search" },
          }),
        );
        registerHeaderContext({ context: ctx, action: vi.fn(), subInput: vi.fn(), navigate });
        return () => h(AppHeader);
      },
    });
    app.mount(root);
    const input = root.querySelector("input")!;
    input.value = "hello";
    input.setSelectionRange(2, 2);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    expect(navigate).not.toHaveBeenCalled();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
    expect(navigate).toHaveBeenLastCalledWith("up");
    input.setSelectionRange(0, 0);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    expect(navigate).toHaveBeenLastCalledWith("left");
    input.setSelectionRange(5, 5);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    expect(navigate).toHaveBeenLastCalledWith("right");
  });

  it("Header 聚焦时把原始 keydown 透传给控制器", async () => {
    root.innerHTML = "";
    const keydown = vi.fn();
    app = createApp({
      setup() {
        const ctx = computed(() =>
          context({
            presentation: "embedded",
            subInput: { value: "hello", placeholder: "Search" },
          }),
        );
        registerHeaderContext({
          context: ctx,
          action: vi.fn(),
          subInput: vi.fn(),
          navigate: vi.fn(),
          keydown,
        });
        return () => h(AppHeader);
      },
    });
    app.mount(root);
    const input = root.querySelector("input")!;
    input.value = "hello";
    input.setSelectionRange(5, 5);
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowUp", code: "ArrowUp", bubbles: true }),
    );
    expect(keydown).toHaveBeenCalledWith(
      expect.objectContaining({ key: "ArrowUp", value: "hello", selectionStart: 5 }),
    );
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(keydown).toHaveBeenLastCalledWith(
      expect.objectContaining({ key: "Escape", value: "hello" }),
    );
  });

  it("无子输入配置时隐藏搜索，胶囊关闭只派发返回上下文动作", () => {
    const action = vi.fn();
    app = createApp(AppHeader, {
      context: context({ presentation: "embedded", subInput: null }),
      onAction: action,
    });
    app.mount(root);
    expect(root.querySelector("input")).toBeNull();
    root.querySelector<HTMLButtonElement>('[aria-label="header.closeContext"]')!.click();
    expect(action).toHaveBeenCalledWith("back");
  });
  it("shows the plugin and command without reserving an empty tab segment", () => {
    app = createApp(AppHeader, {
      context: context({ name: "测试上下文", contextLabel: "查看输入", presentation: "embedded" }),
    });
    app.mount(root);
    expect(root.textContent).toContain("测试上下文");
    expect(root.textContent).toContain("查看输入");
    const command = root.querySelector('[title="查看输入"]')!;
    expect(command.parentElement!.style.minWidth).toBe("");
  });
  it("无上下文标签时移除斜切右段，保留返回按钮与弹性占位", () => {
    app = createApp(AppHeader, {
      context: context({ presentation: "embedded", subInput: null, actions: [] }),
    });
    app.mount(root);
    expect(root.querySelector(".sol-header-name")).toBeNull();
    expect(root.querySelector('[aria-label="header.closeContext"]')).not.toBeNull();
    expect(root.querySelector('[data-slot="header-input"]')?.classList.contains("flex-1")).toBe(
      true,
    );
    expect(root.querySelector('[aria-label="more.menu"]')).toBeNull();
  });
  it("returns to embedded mode directly without invoking the titlebar close action", () => {
    const attach = vi.fn();
    app = createApp(AppHeader, {
      context: context(),
      onAction: (id: string) => {
        if (id === "attach") attach();
        else mocks.action(id);
      },
    });
    app.mount(root);
    expect(root.querySelector('[aria-haspopup="menu"]')).toBeNull();
    const button = root.querySelector<HTMLButtonElement>('[aria-label="header.attach"]')!;
    expect(root.querySelectorAll("button[title]")).toHaveLength(1);
    expect(button.title).toBe("header.attach");
    expect(button.querySelector("svg")).not.toBeNull();
    button.click();
    expect(attach).toHaveBeenCalledOnce();
    expect(mocks.action).not.toHaveBeenCalled();
  });

  it("does not expose detached controls or query their state in the embedded header", () => {
    app = createApp(AppHeader, { context: context({ presentation: "embedded" }) });
    app.mount(root);
    expect(root.querySelector(".sol-window-controls")).toBeNull();
    expect(root.querySelector("button[aria-pressed]")).toBeNull();
    expect(mocks.onResized).not.toHaveBeenCalled();
  });

  it("keeps the minimize, maximize, close order and sends each action to the window", () => {
    app.mount(root);
    const buttons = [...root.querySelectorAll<HTMLButtonElement>(".sol-window-controls button")];
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "window.minimize",
      "window.maximize",
      "window.close",
    ]);
    buttons.forEach((button) => button.click());
    expect(mocks.action.mock.calls).toEqual([["minimize"], ["maximize"], ["close"]]);
  });

  it("uses different glyphs for maximize and restore and follows native resize events", async () => {
    app.mount(root);
    await vi.waitFor(() => expect(mocks.isMaximized).toHaveBeenCalled());
    await nextTick();
    const expand = maximizeButton().querySelector("svg")!.innerHTML;
    expect(maximizeButton().querySelector("use")).toBeNull();
    expect(maximizeButton().getAttribute("aria-label")).toBe("window.maximize");
    maximizeButton().click();
    expect(mocks.action).toHaveBeenCalledWith("maximize");

    mocks.isMaximized.mockResolvedValue(true);
    await mocks.onResized.mock.calls[0]![0]();
    await nextTick();
    expect(maximizeButton().getAttribute("aria-label")).toBe("window.restore");
    expect(maximizeButton().querySelector("svg")!.innerHTML).not.toBe(expand);

    mocks.isMaximized.mockResolvedValue(false);
    await mocks.onResized.mock.calls[0]![0]();
    await nextTick();
    expect(maximizeButton().querySelector("svg")!.innerHTML).toBe(expand);
  });

  it("reads the initial maximized state and removes the native listener on unmount", async () => {
    mocks.isMaximized.mockResolvedValue(true);
    app.mount(root);
    await vi.waitFor(() =>
      expect(maximizeButton().getAttribute("aria-label")).toBe("window.restore"),
    );
    app.unmount();
    expect(mocks.unlisten).toHaveBeenCalledOnce();
  });
});

describe("subinput helpers", () => {
  type HeaderApi = {
    focusSearch(): void;
    insertText(text: string): void;
    deleteBackward(): void;
  };

  function mountWithSubInput(value: string) {
    const subInput = vi.fn();
    app = createApp(AppHeader, {
      context: context({
        presentation: "embedded",
        subInput: { value, placeholder: "Search" },
        actions: [{ id: "attach", label: "header.attach", icon: "attach" }],
      }),
      onSubInput: subInput,
    });
    const api = app.mount(root) as unknown as HeaderApi;
    return { api, subInput, input: root.querySelector("input")! };
  }

  it("insertText 追加文本、光标落到末尾并派发变更", () => {
    const { api, subInput, input } = mountWithSubInput("ab");
    expect(input.value).toBe("ab");
    api.insertText("c");
    expect(input.value).toBe("abc");
    expect(input.selectionStart).toBe(3);
    expect(document.activeElement).toBe(input);
    expect(subInput.mock.calls).toEqual([["abc", false]]);
  });

  it("deleteBackward 删除末尾字符或选区并派发变更", () => {
    const { api, subInput, input } = mountWithSubInput("ab");
    api.deleteBackward();
    expect(input.value).toBe("a");
    expect(subInput.mock.calls).toEqual([["a", false]]);

    input.value = "abc";
    input.setSelectionRange(0, 2);
    api.deleteBackward();
    expect(input.value).toBe("c");
    expect(subInput).toHaveBeenLastCalledWith("c", false);

    input.value = "";
    input.setSelectionRange(0, 0);
    api.deleteBackward();
    expect(subInput).toHaveBeenCalledTimes(2);
  });

  it("无 subinput 时辅助方法安全空操作", () => {
    const subInput = vi.fn();
    app = createApp(AppHeader, {
      context: context({ presentation: "embedded", subInput: null }),
      onSubInput: subInput,
    });
    const api = app.mount(root) as unknown as HeaderApi;
    expect(() => {
      api.focusSearch();
      api.insertText("c");
      api.deleteBackward();
    }).not.toThrow();
    expect(subInput).not.toHaveBeenCalled();
  });

  it("按下 Header 空白区聚焦 subinput 并阻止默认聚焦，按钮与右键不受影响", () => {
    const { input } = mountWithSubInput("");
    const header = root.querySelector("header")!;
    const slot = root.querySelector<HTMLElement>('[data-slot="header-input"]')!;
    const titleSpan = root.querySelector<HTMLElement>('span[title="Settings"]')!;
    const button = root.querySelector<HTMLButtonElement>('[aria-label="header.attach"]')!;

    // Header 是 Tauri 拖拽区，mousedown 之后可能没有 click；必须在 mousedown 阶段聚焦。
    // 同时必须 preventDefault：Chromium 在 mousedown 后的默认聚焦步骤会把焦点移到 body。
    const blank = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    slot.dispatchEvent(blank);
    expect(blank.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(input);

    // 非拖拽子元素（标题文本）同样走聚焦 + 阻止默认聚焦。
    input.blur();
    const onTitle = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    titleSpan.dispatchEvent(onTitle);
    expect(onTitle.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(input);

    input.blur();
    const secondary = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 2 });
    header.dispatchEvent(secondary);
    expect(secondary.defaultPrevented).toBe(false);
    expect(document.activeElement).not.toBe(input);

    button.focus();
    const onButton = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    button.dispatchEvent(onButton);
    expect(onButton.defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(button);
  });

  it("contenteditable=false 视为空白区，可编辑区域不抢焦点", () => {
    const { input } = mountWithSubInput("");
    const header = root.querySelector("header")!;
    const editable = document.createElement("div");
    editable.setAttribute("contenteditable", "true");
    const readonly = document.createElement("div");
    readonly.setAttribute("contenteditable", "false");
    header.append(editable, readonly);

    const editableEvent = new MouseEvent("mousedown", {
      bubbles: true,
      cancelable: true,
      button: 0,
    });
    editable.dispatchEvent(editableEvent);
    expect(editableEvent.defaultPrevented).toBe(false);
    expect(document.activeElement).not.toBe(input);

    const readonlyEvent = new MouseEvent("mousedown", {
      bubbles: true,
      cancelable: true,
      button: 0,
    });
    readonly.dispatchEvent(readonlyEvent);
    expect(readonlyEvent.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(input);
  });
});
