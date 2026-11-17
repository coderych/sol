import type { InvocationContext } from "@sol/core";
import type {
  Unsubscribe,
  CallOptions,
  ActionResult,
  ActionHandler,
  CommandCall,
  CommandOpenResult,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";
import { uiCall } from "../core/call.js";
import { transport } from "../core/transport.js";
import { enterContext } from "../core/context.js";
import { SolError, asSolError } from "../core/errors.js";

export interface CommandsAPI {
  register(handler: string, callback: ActionHandler): Unsubscribe;
  ready(): Promise<void>;
  open(commandId: string, call?: CommandCall, options?: CallOptions): Promise<CommandOpenResult>;
  call(commandId: string, call?: CommandCall, options?: CallOptions): Promise<ActionResult>;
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
            const result = await handler(enterContext(event.context));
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
          }
        },
      );
    }
    await call("commands.ready", {
      apiVersion: 1,
      sdkVersion: "0.1.0",
      handlers: [...handlers.keys()],
    });
  },
  open: (commandId, commandCall, options) =>
    call("commands.open", { commandId, call: commandCall ?? {} }, options),
  call: (commandId, commandCall, options) =>
    call("commands.call", { commandId, call: commandCall ?? {} }, options),
  complete: (invocationId, result) =>
    uiCall("commands.complete", { result: result ?? {} }, { invocationId }),
  fail: (invocationId, error) =>
    uiCall(
      "commands.fail",
      { error: { code: error.code, message: error.message } },
      { invocationId },
    ),
};
