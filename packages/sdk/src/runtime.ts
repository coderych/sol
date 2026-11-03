import type {
  ActionResult,
  ActionHandler,
  InvocationContext,
  JsonValue,
  PluginBridgeError,
  Presentation,
  SettingsSnapshot,
  SolErrorCode,
  SubInputEvent,
  ThemeSnapshot,
  Unsubscribe,
} from "@sol/core/contracts";
import { bridge } from "./bridge.ts";
import { SolError } from "./errors.ts";
import sdkPackage from "../package.json" with { type: "json" };

export const SDK_VERSION = sdkPackage.version;
export const API_VERSION = 2;

type LeaveReason = "replaced" | "returned" | "closed" | "disabled";

interface ContextPayload extends Omit<InvocationContext, "signal"> {
  /** 宿主投影的 handler 名；仍以清单声明为准。 */
  handler?: string;
}

type DispatchPayload =
  | { type: "invoke"; context: ContextPayload }
  | { type: "enter"; context: ContextPayload }
  | { type: "leave"; reason: LeaveReason }
  | { type: "visibility"; visible: boolean }
  | { type: "presentation"; presentation: Presentation }
  | { type: "dispose" }
  | { type: "settings-changed"; snapshot: SettingsSnapshot }
  | { type: "theme"; theme: ThemeSnapshot }
  | { type: "sub-input"; event: SubInputEvent }
  | { type: "clipboard-changed" };

type Listener<T> = (value: T) => void;

function listen<T>(listeners: Set<Listener<T>>, callback: Listener<T>): Unsubscribe {
  listeners.add(callback);
  return () => {
    listeners.delete(callback);
  };
}

function sanitizeError(error: unknown): PluginBridgeError {
  if (error instanceof SolError) {
    return { code: error.code, message: error.message, details: error.details };
  }
  if (error instanceof Error) {
    return { code: "INVALID_CONTEXT", message: error.message };
  }
  return { code: "INVALID_CONTEXT", message: "插件处理失败" };
}

class Runtime {
  private readonly handlers = new Map<string, ActionHandler>();
  private readonly enterListeners = new Set<Listener<InvocationContext>>();
  private readonly visibilityListeners = new Set<Listener<boolean>>();
  private readonly presentationListeners = new Set<Listener<Presentation>>();
  private readonly leaveListeners = new Set<Listener<LeaveReason>>();
  private readonly disposeListeners = new Set<Listener<void>>();
  private readonly settingsListeners = new Set<Listener<SettingsSnapshot>>();
  private readonly themeListeners = new Set<Listener<ThemeSnapshot>>();
  private readonly subInputListeners = new Set<Listener<SubInputEvent>>();
  private readonly clipboardListeners = new Set<Listener<void>>();
  private readonly completed = new Set<string>();
  private active: { invocationId: string; controller: AbortController } | null = null;
  private readyPromise: Promise<void> | null = null;

  register(handler: string, callback: ActionHandler): Unsubscribe {
    if (!handler || typeof callback !== "function") {
      throw new SolError("INVALID_ARGUMENT", "handler 名称与回调不能为空");
    }
    if (this.handlers.has(handler)) {
      throw new SolError("CONFLICT", `handler ${handler} 已注册`);
    }
    this.handlers.set(handler, callback);
    return () => {
      this.handlers.delete(handler);
    };
  }

  ready(): Promise<void> {
    if (!this.readyPromise) {
      this.readyPromise = bridge
        .call("commands.ready", {
          handlers: [...this.handlers.keys()],
          apiVersion: API_VERSION,
          sdkVersion: SDK_VERSION,
        })
        .then(() => undefined)
        .catch((error: unknown) => {
          this.readyPromise = null;
          throw error;
        });
    }
    return this.readyPromise;
  }

  async complete(invocationId: string, data?: JsonValue): Promise<void> {
    if (this.completed.has(invocationId)) {
      return;
    }
    this.completed.add(invocationId);
    await bridge.call("commands.complete", { data: data ?? null }, { invocationId });
  }

  async dispatch(payload: DispatchPayload): Promise<void> {
    switch (payload.type) {
      case "invoke":
        await this.runAction(payload.context);
        return;
      case "enter":
        this.startInvocation(payload.context);
        for (const callback of this.enterListeners) {
          callback(toContextWithSignal(payload.context, this.active?.controller.signal));
        }
        return;
      case "leave":
        this.abortActive();
        for (const callback of this.leaveListeners) callback(payload.reason);
        return;
      case "visibility":
        for (const callback of this.visibilityListeners) callback(payload.visible);
        return;
      case "presentation":
        for (const callback of this.presentationListeners) callback(payload.presentation);
        return;
      case "dispose":
        this.abortActive();
        for (const callback of this.disposeListeners) callback();
        return;
      case "settings-changed":
        for (const callback of this.settingsListeners) callback(payload.snapshot);
        return;
      case "theme":
        for (const callback of this.themeListeners) callback(payload.theme);
        return;
      case "sub-input":
        for (const callback of this.subInputListeners) callback(payload.event);
        return;
      case "clipboard-changed":
        for (const callback of this.clipboardListeners) callback();
        return;
    }
  }

  private async runAction(payload: ContextPayload): Promise<void> {
    this.startInvocation(payload);
    const handler = this.handlers.get(payload.handler ?? payload.commandCode);
    if (!handler) {
      this.completed.add(payload.invocationId);
      await bridge.call(
        "commands.complete",
        { error: { code: "INVALID_CONTEXT", message: "handler 未注册" } },
        { invocationId: payload.invocationId },
      );
      return;
    }
    try {
      const result = await handler(toContextWithSignal(payload, this.active?.controller.signal));
      const data = (result as ActionResult | undefined)?.data;
      if (!this.completed.has(payload.invocationId)) {
        this.completed.add(payload.invocationId);
        await bridge.call(
          "commands.complete",
          { data: data ?? null },
          { invocationId: payload.invocationId },
        );
      }
    } catch (error) {
      if (!this.completed.has(payload.invocationId)) {
        this.completed.add(payload.invocationId);
        await bridge
          .call(
            "commands.complete",
            { error: sanitizeError(error) as unknown as JsonValue },
            { invocationId: payload.invocationId },
          )
          .catch(() => undefined);
      }
    }
  }

  private startInvocation(payload: ContextPayload): void {
    const replaced = this.active !== null && this.active.invocationId !== payload.invocationId;
    this.abortActive();
    if (replaced) {
      for (const callback of this.leaveListeners) callback("replaced");
    }
    this.active = {
      invocationId: payload.invocationId,
      controller: new AbortController(),
    };
  }

  private abortActive(): void {
    this.active?.controller.abort();
    this.active = null;
  }

  onEnter(callback: Listener<InvocationContext>): Unsubscribe {
    return listen(this.enterListeners, callback);
  }
  onVisibilityChange(callback: Listener<boolean>): Unsubscribe {
    return listen(this.visibilityListeners, callback);
  }
  onPresentationChange(callback: Listener<Presentation>): Unsubscribe {
    return listen(this.presentationListeners, callback);
  }
  onLeave(callback: Listener<LeaveReason>): Unsubscribe {
    return listen(this.leaveListeners, callback);
  }
  onDispose(callback: Listener<void>): Unsubscribe {
    return listen(this.disposeListeners, callback);
  }
  onSettingsChange(callback: Listener<SettingsSnapshot>): Unsubscribe {
    return listen(this.settingsListeners, callback);
  }
  onThemeChange(callback: Listener<ThemeSnapshot>): Unsubscribe {
    return listen(this.themeListeners, callback);
  }
  onSubInput(callback: Listener<SubInputEvent>): Unsubscribe {
    return listen(this.subInputListeners, callback);
  }
  onClipboardChange(callback: Listener<void>): Unsubscribe {
    return listen(this.clipboardListeners, callback);
  }

  get pendingCalls(): number {
    return bridge.pending;
  }
}

function toContextWithSignal(
  payload: ContextPayload,
  signal: AbortSignal | undefined,
): InvocationContext {
  return { ...payload, signal: signal ?? new AbortController().signal };
}

export const runtime = new Runtime();

declare global {
  interface Window {
    __SOL_PLUGIN_DISPATCH__?: (payload: DispatchPayload) => void;
  }
  // QuickJS helper 注入的脚本调度入口；WebView 不设置。
  var __SOL_SCRIPT_DISPATCH__: ((payload: DispatchPayload) => Promise<void>) | undefined;
}

if (typeof window !== "undefined") {
  window.__SOL_PLUGIN_DISPATCH__ = (payload) => {
    void runtime.dispatch(payload);
  };
} else {
  globalThis.__SOL_SCRIPT_DISPATCH__ = (payload) => runtime.dispatch(payload);
}

export type { LeaveReason, DispatchPayload, SolErrorCode };
export { SolError };
