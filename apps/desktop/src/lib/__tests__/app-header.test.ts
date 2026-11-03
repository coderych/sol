// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import type { HeaderContext } from "../header-context.js";
import AppHeader from "../../components/AppHeader.vue";

const mocks = vi.hoisted(() => ({
  isMaximized: vi.fn(),
  isAlwaysOnTop: vi.fn(),
  setAlwaysOnTop: vi.fn(),
  onResized: vi.fn(),
  unlisten: vi.fn(),
  action: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => mocks }));
vi.mock("@/lib/host", () => ({
  host: { windowSetBlurSuppressed: async () => {} },
}));
vi.mock("@/composables/use-i18n", () => ({ useI18n: () => ({ t: (key: string) => key }) }));
vi.mock("@/components/EntityIcon.vue", () => ({ default: { render: () => null } }));
vi.mock("@sol/ui", () => {
  const slot = { template: "<div><slot /></div>" };
  return {
    DropdownMenu: slot,
    DropdownMenuContent: slot,
    DropdownMenuItem: {
      emits: ["select"],
      template: "<button @click=\"$emit('select')\"><slot /></button>",
    },
    DropdownMenuLabel: slot,
    DropdownMenuSeparator: slot,
    DropdownMenuTrigger: slot,
  };
});

function context(partial: Partial<HeaderContext> = {}): HeaderContext {
  return {
    name: "Settings",
    iconUrl: null,
    presentation: "detached",
    subInput: { value: "", placeholder: "Search" },
    actions: [{ id: "attach", label: "more.close", group: "window", icon: "close" }],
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
  mocks.isAlwaysOnTop.mockResolvedValue(false);
  mocks.setAlwaysOnTop.mockResolvedValue(undefined);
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
  it("returns to embedded mode from the menu without invoking the titlebar close action", () => {
    const attach = vi.fn();
    app = createApp(AppHeader, {
      context: context(),
      onAction: (id: string) => {
        if (id === "attach") attach();
        else mocks.action(id);
      },
    });
    app.mount(root);
    const close = [...root.querySelectorAll("button")].find(
      (button) => button.textContent?.trim() === "more.close",
    )!;
    close.click();
    expect(attach).toHaveBeenCalledOnce();
    expect(mocks.action).not.toHaveBeenCalled();
  });

  it("does not expose detached controls or query their state in the embedded header", () => {
    app = createApp(AppHeader, { context: context({ presentation: "embedded" }) });
    app.mount(root);
    expect(root.querySelector(".sol-window-controls")).toBeNull();
    expect(root.querySelector("button[aria-pressed]")).toBeNull();
    expect(mocks.isAlwaysOnTop).not.toHaveBeenCalled();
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

  it("does not toggle the pin twice while a native update is pending", async () => {
    let complete!: () => void;
    mocks.setAlwaysOnTop.mockReturnValue(
      new Promise<void>((resolve) => {
        complete = resolve;
      }),
    );
    app.mount(root);
    const pin = root.querySelector<HTMLButtonElement>("button[aria-pressed]")!;
    await vi.waitFor(() => expect(pin.disabled).toBe(false));
    pin.click();
    await nextTick();
    expect(pin.disabled).toBe(true);
    expect(pin.getAttribute("aria-pressed")).toBe("false");
    pin.click();
    expect(mocks.setAlwaysOnTop).toHaveBeenCalledOnce();
    complete();
    await vi.waitFor(() => expect(pin.getAttribute("aria-pressed")).toBe("true"));
  });

  it("pins and unpins the detached window using the native always-on-top state", async () => {
    app.mount(root);
    const pin = root.querySelector<HTMLButtonElement>("button[aria-pressed]")!;
    await vi.waitFor(() => expect(pin.disabled).toBe(false));
    expect(pin.getAttribute("aria-pressed")).toBe("false");
    pin.click();
    await vi.waitFor(() => expect(pin.getAttribute("aria-pressed")).toBe("true"));
    expect(mocks.setAlwaysOnTop).toHaveBeenLastCalledWith(true);
    expect(pin.getAttribute("aria-label")).toBe("window.unpin");
    await vi.waitFor(() => expect(pin.disabled).toBe(false));
    pin.click();
    await vi.waitFor(() => expect(pin.getAttribute("aria-pressed")).toBe("false"));
    expect(mocks.setAlwaysOnTop).toHaveBeenLastCalledWith(false);
  });

  it("restores an existing pin state and leaves it unchanged if the native update fails", async () => {
    mocks.isAlwaysOnTop.mockResolvedValue(true);
    mocks.setAlwaysOnTop.mockRejectedValue(new Error("native failure"));
    app.mount(root);
    const pin = root.querySelector<HTMLButtonElement>("button[aria-pressed]")!;
    await vi.waitFor(() => expect(pin.disabled).toBe(false));
    expect(pin.getAttribute("aria-pressed")).toBe("true");
    pin.click();
    await vi.waitFor(() => expect(mocks.setAlwaysOnTop).toHaveBeenCalledWith(false));
    await vi.waitFor(() => expect(pin.disabled).toBe(false));
    expect(pin.getAttribute("aria-pressed")).toBe("true");
  });

  it("uses different glyphs for maximize and restore and follows native resize events", async () => {
    app.mount(root);
    await vi.waitFor(() => expect(mocks.isMaximized).toHaveBeenCalled());
    await nextTick();
    const expand = maximizeButton().querySelector("use")!.getAttribute("href");
    expect(expand).toMatch(/#maximize$/);
    expect(maximizeButton().getAttribute("aria-label")).toBe("window.maximize");
    maximizeButton().click();
    expect(mocks.action).toHaveBeenCalledWith("maximize");

    mocks.isMaximized.mockResolvedValue(true);
    await mocks.onResized.mock.calls[0]![0]();
    await nextTick();
    expect(maximizeButton().getAttribute("aria-label")).toBe("window.restore");
    expect(maximizeButton().querySelector("use")!.getAttribute("href")).toMatch(/#restore$/);

    mocks.isMaximized.mockResolvedValue(false);
    await mocks.onResized.mock.calls[0]![0]();
    await nextTick();
    expect(maximizeButton().querySelector("use")!.getAttribute("href")).toBe(expand);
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
