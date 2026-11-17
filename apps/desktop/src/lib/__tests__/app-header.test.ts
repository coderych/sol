// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import type { HeaderContext } from "../header-context.js";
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
  root.querySelector<HTMLButtonElement>(".sol-window-controls button:nth-child(1)")!;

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

  it("keeps the maximize, minimize, close order and sends each action to the window", () => {
    app.mount(root);
    const buttons = [...root.querySelectorAll<HTMLButtonElement>(".sol-window-controls button")];
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "window.maximize",
      "window.minimize",
      "window.close",
    ]);
    buttons.forEach((button) => button.click());
    expect(mocks.action.mock.calls).toEqual([["maximize"], ["minimize"], ["close"]]);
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
