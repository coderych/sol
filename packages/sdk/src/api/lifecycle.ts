import type { Unsubscribe, InvocationContext, Presentation } from "@sol/core";
import { on } from "../core/bridge.js";
import { requireUi } from "../core/transport.js";
import { enterContext } from "../core/context.js";
import { leaveContext } from "../core/context.js";

export interface LifecycleAPI {
  onEnter(callback: (context: InvocationContext) => void | Promise<void>): Unsubscribe;
  onShow(callback: () => void): Unsubscribe;
  onHide(callback: () => void): Unsubscribe;
  onDetached(callback: () => void): Unsubscribe;
  onAttached(callback: () => void): Unsubscribe;
  onLeave(callback: (reason: "replaced" | "returned" | "closed" | "disabled") => void): Unsubscribe;
  onDispose(callback: () => void): Unsubscribe;
}

function onState<T>(type: string, value: T, callback: () => void): Unsubscribe {
  requireUi();
  let previous: T | undefined;
  return on<T>(type, (next) => {
    // 宿主显隐操作与状态同步可能重复通知同一个状态。
    const changed = next !== previous;
    previous = next;
    if (changed && next === value) callback();
  });
}

export const lifecycle: LifecycleAPI = {
  onEnter: (callback) => {
    requireUi();
    return on<Omit<InvocationContext, "signal">>("enter", (context) => {
      void callback(enterContext(context));
    });
  },
  onShow: (callback) => onState("visibility", true, callback),
  onHide: (callback) => onState("visibility", false, callback),
  onDetached: (callback) => onState<Presentation>("presentation", "detached", callback),
  onAttached: (callback) => onState<Presentation>("presentation", "embedded", callback),
  onLeave: (callback) => {
    requireUi();
    return on<"replaced" | "returned" | "closed" | "disabled">("leave", (reason) => {
      leaveContext();
      callback(reason);
    });
  },
  onDispose: (callback) => {
    requireUi();
    return on("dispose", () => {
      leaveContext();
      callback();
    });
  },
};
