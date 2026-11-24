import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { sol, type InvocationContext } from "../index.js";
import type { Transport } from "../core/transport.js";

const listeners = new Set<(event: { type: string; payload: unknown }) => void>();

function dispatch(type: string, payload: unknown): void {
  for (const callback of listeners) callback({ type, payload });
}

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

afterEach(() => {
  dispatch("dispose", null);
  vi.unstubAllGlobals();
});

it("显示和隐藏分别通知，重复状态不重复触发，下次显示仍通知", () => {
  const events: string[] = [];
  sol.lifecycle.onShow(() => events.push("show"));
  sol.lifecycle.onHide(() => events.push("hide"));
  for (const visible of [true, true, false, false, true]) dispatch("visibility", visible);
  expect(events).toEqual(["show", "hide", "show"]);
  dispatch("presentation", "detached");
  expect(events).toEqual(["show", "hide", "show"]);
});

it("分离和嵌入分别通知，其他展示形态不误报附着", () => {
  const events: string[] = [];
  sol.lifecycle.onDetached(() => events.push("detached"));
  sol.lifecycle.onAttached(() => events.push("attached"));
  for (const presentation of [
    "detached",
    "detached",
    "embedded",
    "embedded",
    "detached",
    "settings",
    "overlay",
  ])
    dispatch("presentation", presentation);
  expect(events).toEqual(["detached", "attached", "detached"]);
  dispatch("visibility", false);
  expect(events).toEqual(["detached", "attached", "detached"]);
});

it("重复取消订阅安全，其他订阅仍能接收通知", () => {
  const removed = vi.fn();
  const active = vi.fn();
  const unsubscribe = sol.lifecycle.onShow(removed);
  sol.lifecycle.onShow(active);
  unsubscribe();
  unsubscribe();
  dispatch("visibility", true);
  expect(removed).not.toHaveBeenCalled();
  expect(active).toHaveBeenCalledOnce();
  expect(active).toHaveBeenCalledWith();
});

it("显隐和分离不结束当前调用，离开时仍取消调用 signal", () => {
  let context: InvocationContext | undefined;
  sol.lifecycle.onEnter((next) => {
    context = next;
  });
  sol.lifecycle.onShow(() => {});
  sol.lifecycle.onHide(() => {});
  sol.lifecycle.onDetached(() => {});
  sol.lifecycle.onAttached(() => {});
  sol.lifecycle.onLeave(() => {});
  dispatch("enter", { invocationId: "one", sessionId: "session" });
  dispatch("visibility", true);
  dispatch("visibility", false);
  dispatch("presentation", "detached");
  dispatch("presentation", "embedded");
  expect(context!.signal.aborted).toBe(false);
  dispatch("leave", "returned");
  expect(context!.signal.aborted).toBe(true);
});

it.each(["onShow", "onHide", "onDetached", "onAttached"] as const)(
  "%s 只允许 UI 会话",
  (method) => {
    vi.stubGlobal("__SOL_TRANSPORT__", { kind: "script" });
    expect(() => sol.lifecycle[method](() => {})).toThrow("此 API 需要页面会话");
  },
);
