import type { InvocationContext } from "@sol/core";

let current: AbortController | undefined;
let invocationId: string | undefined;
export function enterContext(context: Omit<InvocationContext, "signal">): InvocationContext {
  if (current && invocationId === context.invocationId)
    return { ...context, signal: current.signal };
  current?.abort();
  current = new AbortController();
  invocationId = context.invocationId;
  return { ...context, signal: current.signal };
}
export function leaveContext(): void {
  current?.abort();
  current = undefined;
  invocationId = undefined;
}
