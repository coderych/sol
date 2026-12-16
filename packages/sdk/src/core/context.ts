import type { InvocationContext } from "@sol/core";

let current: AbortController | undefined;
let currentInvocationId: string | undefined;
const scriptControllers = new Map<string, AbortController>();

export function enterContext(context: Omit<InvocationContext, "signal">): InvocationContext {
  if (current && currentInvocationId === context.invocationId)
    return { ...context, signal: current.signal };
  current?.abort();
  current = new AbortController();
  currentInvocationId = context.invocationId;
  return { ...context, signal: current.signal };
}

export function leaveContext(): void {
  current?.abort();
  current = undefined;
  currentInvocationId = undefined;
}

export function enterScriptContext(context: Omit<InvocationContext, "signal">): InvocationContext {
  let controller = scriptControllers.get(context.invocationId);
  if (!controller) {
    controller = new AbortController();
    scriptControllers.set(context.invocationId, controller);
  }
  return { ...context, signal: controller.signal };
}

export function leaveScriptContext(invocationId: string, abort = false): void {
  const controller = scriptControllers.get(invocationId);
  if (!controller) return;
  scriptControllers.delete(invocationId);
  if (abort) controller.abort();
}
