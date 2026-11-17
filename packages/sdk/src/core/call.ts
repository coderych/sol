import type { CallOptions } from "@sol/core";
import { call } from "./bridge.js";
import { requireUi } from "./transport.js";
export async function uiCall<T>(
  method: string,
  params: unknown = {},
  options?: CallOptions,
): Promise<T> {
  requireUi();
  return call<T>(method, params, options);
}
