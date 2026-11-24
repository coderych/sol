import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { sol, type DefaultActionEvent } from "../index.js";
import type { Transport } from "../core/transport.js";

const listeners = new Set<(event: { type: string; payload: unknown }) => void>();

beforeEach(() => {
  listeners.clear();
  vi.stubGlobal("__SOL_TRANSPORT__", {
    kind: "ui",
    invoke: vi.fn(),
    subscribe: (callback) => {
      listeners.add(callback);
      return () => listeners.delete(callback);
    },
  } satisfies Transport);
});

afterEach(() => vi.unstubAllGlobals());

it("默认动作监听共享取消状态，取消订阅后不再处理后续事件", () => {
  const cancel = sol.ui.onDefaultAction((event) => event.preventDefault());
  const observed = vi.fn<(event: DefaultActionEvent) => void>();
  sol.ui.onDefaultAction(observed);
  const dispatch = () => {
    const payload = Object.assign(new Event("default-action", { cancelable: true }), {
      action: "escape" as const,
      source: "header" as const,
    });
    for (const callback of listeners) callback({ type: "default-action", payload });
    return payload;
  };
  const first = dispatch();
  expect(first.defaultPrevented).toBe(true);
  expect(observed).toHaveBeenLastCalledWith(first);
  cancel();
  cancel();
  expect(dispatch().defaultPrevented).toBe(false);
});

it("Header 原始按键通知不会变成默认动作事件", () => {
  const callback = vi.fn();
  sol.ui.onDefaultAction(callback);
  for (const listener of listeners) listener({ type: "header-key", payload: { key: "Escape" } });
  expect(callback).not.toHaveBeenCalled();
});

it("默认动作监听只允许 UI 会话", () => {
  vi.stubGlobal("__SOL_TRANSPORT__", { kind: "script" });
  expect(() => sol.ui.onDefaultAction(() => {})).toThrow("此 API 需要页面会话");
});
