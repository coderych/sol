import { readFileSync } from "node:fs";
import { Window, type Event, type IKeyboardEventInit } from "happy-dom";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const source = readFileSync(
  new URL("../../../src-tauri/src/plugins/ui-bridge.js", import.meta.url),
  "utf8",
);
const invoke = vi.fn();
let window: Window;

beforeEach(() => {
  invoke.mockReset().mockResolvedValue({ ok: true });
  window = new Window();
  Object.assign(window, { __TAURI_INTERNALS__: { invoke } });
  window.eval(source);
});

afterEach(async () => {
  await window.happyDOM.close();
});

function escape(init: IKeyboardEventInit = {}) {
  const input = window.document.createElement("input");
  window.document.body.append(input);
  const legacyClose = vi.fn((event: Event) => event.preventDefault());
  input.addEventListener("keydown", legacyClose);
  input.dispatchEvent(
    new window.KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
      cancelable: true,
      ...init,
    }),
  );
  return legacyClose;
}

function onDefaultAction(callback: (event: Event & { action: string; source: string }) => void) {
  return window
    .eval("globalThis.__SOL_TRANSPORT__")
    .subscribe((event: { type: string; payload: Event & { action: string; source: string } }) => {
      if (event.type === "default-action") callback(event.payload);
    });
}

it.each(["content", "header"])("插件可取消来自 %s 的单次 ESC，下次仍执行默认动作", (source) => {
  const seen: boolean[] = [];
  const unsubscribe = onDefaultAction((event) => {
    expect(event).toMatchObject({ action: "escape", source });
    event.preventDefault();
  });
  onDefaultAction((event) => seen.push(event.defaultPrevented));
  const press = () => {
    if (source === "content") expect(escape()).not.toHaveBeenCalled();
    else
      window.eval(
        'globalThis.__SOL_DELIVER__({type:"default-action",payload:{action:"escape",source:"header"}})',
      );
  };
  press();
  expect(seen).toEqual([true]);
  expect(invoke).not.toHaveBeenCalled();
  unsubscribe();
  press();
  expect(seen).toEqual([true, false]);
  expect(invoke).toHaveBeenCalledOnce();
});

it.each(["content", "header"])("%s 的默认分离也可取消，取消 ESC 不影响分离", (source) => {
  const unsubscribe = onDefaultAction((event) => event.preventDefault());
  const press = () => {
    if (source === "content")
      window.document.body.dispatchEvent(
        new window.KeyboardEvent("keydown", { key: "d", ctrlKey: true, bubbles: true }),
      );
    else
      window.eval(
        'globalThis.__SOL_DELIVER__({type:"default-action",payload:{action:"toggleDetached",source:"header"}})',
      );
  };
  press();
  expect(invoke).not.toHaveBeenCalled();
  unsubscribe();
  onDefaultAction((event) => {
    if (event.action === "escape") event.preventDefault();
  });
  press();
  expect(invoke).toHaveBeenCalledWith("plugin_bridge", {
    request: expect.objectContaining({ method: "window.toggleDetached", params: {} }),
  });
});

it("无插件监听时立即执行 Header 默认动作，不在 SDK 注册后重放", () => {
  window.eval(
    'globalThis.__SOL_DELIVER__({type:"default-action",payload:{action:"escape",source:"header"}})',
  );
  expect(invoke).toHaveBeenCalledOnce();
  const callback = vi.fn();
  onDefaultAction(callback);
  expect(callback).not.toHaveBeenCalled();
});

it("一个监听器异常不阻止其他监听器取消，也不吞掉未取消的默认动作", () => {
  const error = vi.spyOn(window.console, "error").mockImplementation(() => {});
  onDefaultAction(() => {
    throw new Error("plugin failed");
  });
  const unsubscribe = onDefaultAction((event) => event.preventDefault());
  escape();
  expect(invoke).not.toHaveBeenCalled();
  unsubscribe();
  escape();
  expect(invoke).toHaveBeenCalledOnce();
  expect(error).toHaveBeenCalledTimes(2);
});

it("异步取消不能撤回已执行的默认动作", async () => {
  onDefaultAction(async (event) => {
    await Promise.resolve();
    event.preventDefault();
  });
  escape();
  await Promise.resolve();
  expect(invoke).toHaveBeenCalledOnce();
});

it("宿主先处理 ESC，旧插件的输入框关闭逻辑不能抢先执行", () => {
  expect(escape()).not.toHaveBeenCalled();
  expect(invoke).toHaveBeenCalledWith("plugin_bridge", {
    request: { requestId: "escape", method: "window.escape", params: {} },
  });
});

it.each(["dropdown-menu-content", "dialog-content", "alert-dialog-content", "select-content"])(
  "打开 %s 时 ESC 留给弹层，不退出插件",
  (slot) => {
    const popup = window.document.createElement("div");
    popup.dataset.slot = slot;
    window.document.body.append(popup);
    expect(escape()).toHaveBeenCalledOnce();
    expect(invoke).not.toHaveBeenCalled();
  },
);

it("插件禁用宿主 ESC 后可自行处理，输入法组合和重复按键也不退出", () => {
  for (const init of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    expect(escape(init)).toHaveBeenCalledOnce();
  }
  window.eval("globalThis.__SOL_SET_ESCAPE_ENABLED__(false)");
  expect(escape()).toHaveBeenCalledOnce();
  expect(invoke).not.toHaveBeenCalled();
});

it("宿主主题通过 :where(:root) 注入 <head> 首位，不写内联变量且可被插件样式覆盖", () => {
  const pluginStyle = window.document.createElement("style");
  pluginStyle.textContent = ":root { --focus-border: #111111; }";
  window.document.head.append(pluginStyle);

  window.eval(
    'globalThis.__SOL_APPLY_THEME__({snapshot:{appearance:"light",reducedMotion:false,fontScale:1},tokens:{"--background":"#fbfcfc","--focus-border":"#a3a3a3"}})',
  );

  const root = window.document.documentElement;
  expect(root.style.getPropertyValue("--focus-border")).toBe("");
  expect(root.style.getPropertyValue("--background")).toBe("");
  const hostStyle = window.document.querySelector("style[data-sol-host-theme]");
  expect(hostStyle).not.toBeNull();
  expect(window.document.head.firstChild).toBe(hostStyle);
  expect(hostStyle?.textContent).toContain(":where(:root){");
  expect(hostStyle?.textContent).toContain("--focus-border:#a3a3a3;");
  expect(root.classList.contains("dark")).toBe(false);

  window.eval(
    'globalThis.__SOL_APPLY_THEME__({snapshot:{appearance:"dark",reducedMotion:true,fontScale:1},tokens:{"--background":"#434444","--focus-border":"#8a8a8a"}})',
  );
  expect(root.classList.contains("dark")).toBe(true);
  expect(root.dataset.solReducedMotion).toBe("true");
  expect(hostStyle?.textContent).toContain("--focus-border:#8a8a8a;");
});

it("document.head 尚未就绪时应用主题不会触发 MutationObserver 死循环，head 出现后迁移到位", async () => {
  const fresh = new Window();
  Object.assign(fresh, { __TAURI_INTERNALS__: { invoke } });
  fresh.document.head.remove();
  expect(fresh.document.head).toBeNull();
  fresh.eval(source);
  fresh.eval(
    'globalThis.__SOL_APPLY_THEME__({snapshot:{appearance:"dark",reducedMotion:false,fontScale:1},tokens:{"--background":"#111111"}})',
  );

  // 让微任务队列充分刷新；若存在死循环会阻塞或持续改写 style 节点。
  await new Promise((resolve) => setTimeout(resolve, 20));
  const style = fresh.document.querySelector("style[data-sol-host-theme]");
  expect(style?.parentNode).toBe(fresh.document.documentElement);

  const head = fresh.document.createElement("head");
  fresh.document.documentElement.prepend(head);
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(head.firstChild).toBe(style);
  await fresh.happyDOM.close();
});

it("忽略 tauri-plugin-notification 权限探针的未捕获拒绝，不上报为插件错误", () => {
  const event = new window.Event("unhandledrejection", { cancelable: true }) as Event & {
    reason: unknown;
  };
  event.reason =
    "notification.is_permission_granted not allowed. Permissions associated with this command: notification:allow-is-permission-granted";
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  expect(invoke).not.toHaveBeenCalled();
});
