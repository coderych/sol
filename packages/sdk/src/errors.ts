import type {
  JsonObject,
  PluginBridgeError,
  PluginBridgeResponse,
  SolErrorCode,
} from "@sol/core/contracts";

/** 插件侧统一错误；宿主返回的脱敏错误由此重建。 */
export class SolError extends Error {
  readonly code: SolErrorCode;
  readonly details?: JsonObject;

  constructor(code: SolErrorCode, message: string, details?: JsonObject) {
    super(message);
    this.name = "SolError";
    this.code = code;
    this.details = details;
  }
}

export function fromBridgeError(error: PluginBridgeError): SolError {
  return new SolError(error.code, error.message, error.details);
}

export function cancelledError(): SolError {
  return new SolError("CANCELLED", "调用已取消");
}

export function timeoutError(): SolError {
  return new SolError("TIMEOUT", "调用超时");
}

type InvokeFn = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

interface TauriInternals {
  invoke?: InvokeFn;
}

export interface ScriptBridgeRequest {
  requestId: string;
  invocationId?: string;
  method: string;
  params: Record<string, import("@sol/core/contracts").JsonValue>;
}

export interface ScriptBridge {
  invoke(request: ScriptBridgeRequest): unknown;
}

/** 不依赖 @tauri-apps/api：插件只需要宿主注入的内部 invoke。 */
export function resolveInvoke(): InvokeFn | null {
  const internals = (globalThis as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  return typeof internals?.invoke === "function" ? internals.invoke.bind(internals) : null;
}

/** QuickJS helper 由宿主注入同步桥；返回对象由宿主校验，不在此信任。 */
export function resolveScriptBridge(): ScriptBridge | null {
  const bridge = (globalThis as { __SOL_SCRIPT_BRIDGE__?: ScriptBridge }).__SOL_SCRIPT_BRIDGE__;
  return typeof bridge?.invoke === "function" ? bridge : null;
}

export function isBridgeResponse(value: unknown): value is PluginBridgeResponse {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Partial<PluginBridgeResponse>;
  return typeof candidate.requestId === "string" && typeof candidate.ok === "boolean";
}

export function nextRequestId(): string {
  const crypto = globalThis.crypto;
  if (crypto && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `req-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}
