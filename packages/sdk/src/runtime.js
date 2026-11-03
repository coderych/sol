import { bridge } from "./bridge.js";
import { SolError } from "./errors.js";
function listen(listeners, callback) {
  listeners.add(callback);
  return () => {
    listeners.delete(callback);
  };
}
function sanitizeError(error) {
  if (error instanceof SolError) {
    return { code: error.code, message: error.message, details: error.details };
  }
  if (error instanceof Error) {
    return { code: "INVALID_CONTEXT", message: error.message };
  }
  return { code: "INVALID_CONTEXT", message: "插件处理失败" };
}
class Runtime {
  handlers = new Map();
  enterListeners = new Set();
  visibilityListeners = new Set();
  presentationListeners = new Set();
  leaveListeners = new Set();
  disposeListeners = new Set();
  settingsListeners = new Set();
  themeListeners = new Set();
  subInputListeners = new Set();
  clipboardListeners = new Set();
  completed = new Set();
  active = null;
  readyPromise = null;
  register(handler, callback) {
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
  ready() {
    if (!this.readyPromise) {
      this.readyPromise = bridge
        .call("commands.ready", { handlers: [...this.handlers.keys()] })
        .then(() => undefined)
        .catch((error) => {
          this.readyPromise = null;
          throw error;
        });
    }
    return this.readyPromise;
  }
  async complete(invocationId, data) {
    if (this.completed.has(invocationId)) {
      return;
    }
    this.completed.add(invocationId);
    await bridge.call("commands.complete", { data: data ?? null }, { invocationId });
  }
  async dispatch(payload) {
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
  async runAction(payload) {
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
      const data = result?.data;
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
            { error: sanitizeError(error) },
            { invocationId: payload.invocationId },
          )
          .catch(() => undefined);
      }
    }
  }
  startInvocation(payload) {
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
  abortActive() {
    this.active?.controller.abort();
    this.active = null;
  }
  onEnter(callback) {
    return listen(this.enterListeners, callback);
  }
  onVisibilityChange(callback) {
    return listen(this.visibilityListeners, callback);
  }
  onPresentationChange(callback) {
    return listen(this.presentationListeners, callback);
  }
  onLeave(callback) {
    return listen(this.leaveListeners, callback);
  }
  onDispose(callback) {
    return listen(this.disposeListeners, callback);
  }
  onSettingsChange(callback) {
    return listen(this.settingsListeners, callback);
  }
  onThemeChange(callback) {
    return listen(this.themeListeners, callback);
  }
  onSubInput(callback) {
    return listen(this.subInputListeners, callback);
  }
  onClipboardChange(callback) {
    return listen(this.clipboardListeners, callback);
  }
  get pendingCalls() {
    return bridge.pending;
  }
}
function toContextWithSignal(payload, signal) {
  return { ...payload, signal: signal ?? new AbortController().signal };
}
export const runtime = new Runtime();
if (typeof window !== "undefined") {
  window.__SOL_PLUGIN_DISPATCH__ = (payload) => {
    void runtime.dispatch(payload);
  };
}
export { SolError };
