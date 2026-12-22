import type {
  ActionHandler,
  ActionResult,
  CallOptions,
  CommandCall,
  CommandDispatchTarget,
  CommandOpenResult,
  DynamicCommand,
  DynamicCommandInput,
  InvocationContext,
  Unsubscribe,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";
import { uiCall } from "../core/call.js";
import { transport } from "../core/transport.js";
import { enterScriptContext, leaveScriptContext } from "../core/context.js";
import { SolError, asSolError } from "../core/errors.js";

export interface CommandsAPI {
  register(handler: string, callback: ActionHandler): Unsubscribe;
  ready(): Promise<void>;
  open(commandId: string, call?: CommandCall, options?: CallOptions): Promise<CommandOpenResult>;
  call(commandId: string, call?: CommandCall, options?: CallOptions): Promise<ActionResult>;
  dispatch(
    target: CommandDispatchTarget,
    call?: CommandCall,
    options?: CallOptions,
  ): Promise<CommandOpenResult>;
  listDynamic(codes?: string[], options?: CallOptions): Promise<DynamicCommand[]>;
  upsertDynamic(command: DynamicCommandInput, options?: CallOptions): Promise<DynamicCommand>;
  removeDynamic(code: string, options?: CallOptions): Promise<boolean>;
  getShortcut(commandId: string, options?: CallOptions): Promise<string | null>;
  openShortcutSettings(commandId?: string, options?: CallOptions): Promise<void>;
  complete(invocationId: string, result?: ActionResult): Promise<void>;
  fail(invocationId: string, error: SolError): Promise<void>;
}

const handlers = new Map<string, ActionHandler>();
let subscribed = false;
export const commands: CommandsAPI = {
  register(handler, callback) {
    if (transport().kind !== "script")
      throw new SolError("INVALID_CONTEXT", "只有 script 可以注册 handler");
    if (handlers.has(handler)) throw new SolError("INVALID_ARGUMENT", "handler 已注册");
    handlers.set(handler, callback);
    return () => {
      handlers.delete(handler);
    };
  },
  async ready() {
    if (transport().kind === "script" && !subscribed) {
      subscribed = true;
      on<{ handler: string; context: Omit<InvocationContext, "signal"> }>(
        "invoke",
        async (event) => {
          try {
            const handler = handlers.get(event.handler);
            if (!handler) throw new SolError("INVALID_CONTEXT", "handler 未注册");
            const result = await handler(enterScriptContext(event.context));
            transport().send?.({
              type: "complete",
              invocationId: event.context.invocationId,
              result: result ?? {},
            });
          } catch (error) {
            const failure = asSolError(error);
            transport().send?.({
              type: "error",
              invocationId: event.context.invocationId,
              error: { code: failure.code, message: failure.message },
            });
          } finally {
            leaveScriptContext(event.context.invocationId);
          }
        },
      );
    }
    try {
      await call("commands.ready", {
        handlers: [...handlers.keys()],
      });
    } catch (error) {
      const failure = asSolError(error);
      if (failure.code !== "CANCELLED" && failure.code !== "INVALID_CONTEXT") throw failure;
    }
  },
  open: (commandId, commandCall, options) =>
    call("commands.open", { commandId, call: commandCall ?? {} }, options),
  call: (commandId, commandCall, options) =>
    call("commands.call", { commandId, call: commandCall ?? {} }, options),
  dispatch: (target, commandCall, options) =>
    call("commands.dispatch", { target, call: commandCall ?? {} }, options),
  listDynamic: (codes, options) => call("commands.listDynamic", { codes: codes ?? null }, options),
  upsertDynamic: (command, options) => call("commands.upsertDynamic", { command }, options),
  removeDynamic: (code, options) => call("commands.removeDynamic", { code }, options),
  getShortcut: (commandId, options) => call("commands.getShortcut", { commandId }, options),
  openShortcutSettings: (commandId, options) =>
    call("commands.openShortcutSettings", { commandId: commandId ?? null }, options),
  complete: (invocationId, result) =>
    uiCall("commands.complete", { result: result ?? {} }, { invocationId }),
  fail: (invocationId, error) =>
    uiCall(
      "commands.fail",
      { error: { code: error.code, message: error.message } },
      { invocationId },
    ),
};
