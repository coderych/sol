import type { Unsubscribe, InvocationContext, Presentation } from "@sol/core";
import { on } from "../core/bridge.js";
import { requireUi } from "../core/transport.js";
import { enterContext } from "../core/context.js";
import { leaveContext } from "../core/context.js";

export interface LifecycleAPI {
  onEnter(callback: (context: InvocationContext) => void | Promise<void>): Unsubscribe;
  onVisibilityChange(callback: (visible: boolean) => void): Unsubscribe;
  onPresentationChange(callback: (presentation: Presentation) => void): Unsubscribe;
  onLeave(callback: (reason: "replaced" | "returned" | "closed" | "disabled") => void): Unsubscribe;
  onDispose(callback: () => void): Unsubscribe;
}

export const lifecycle: LifecycleAPI = {
  onEnter: (callback) => {
    requireUi();
    return on<Omit<InvocationContext, "signal">>("enter", (context) => {
      void callback(enterContext(context));
    });
  },
  onVisibilityChange: (callback) => {
    requireUi();
    return on("visibility", callback);
  },
  onPresentationChange: (callback) => {
    requireUi();
    return on("presentation", callback);
  },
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
