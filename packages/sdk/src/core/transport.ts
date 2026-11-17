import type { Unsubscribe } from "@sol/core";
import { SolError } from "./errors.js";

export interface BridgeRequest {
  requestId: string;
  timeoutMs?: number;
  invocationId?: string;
  method: string;
  params: unknown;
}
export type BridgeResponse =
  | { requestId: string; ok: true; result: unknown }
  | { requestId: string; ok: false; error: unknown };
export interface Transport {
  kind: "script" | "ui";
  invoke(request: BridgeRequest): Promise<BridgeResponse> | BridgeResponse;
  invokeBinary?(
    request: BridgeRequest,
    bytes: Uint8Array,
  ): Promise<BridgeResponse> | BridgeResponse;
  subscribe(callback: (event: { type: string; payload: unknown }) => void): Unsubscribe;
  send?(frame: unknown): void;
}

export function transport(): Transport {
  const injected = (globalThis as typeof globalThis & { __SOL_TRANSPORT__?: Transport })
    .__SOL_TRANSPORT__;
  if (!injected) throw new SolError("INVALID_CONTEXT", "此 API 只能在 Sol 插件会话中调用");
  return injected;
}

export function requireUi(): void {
  if (transport().kind !== "ui") throw new SolError("INVALID_CONTEXT", "此 API 需要页面会话");
}
