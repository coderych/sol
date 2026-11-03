/** 插件侧统一错误；宿主返回的脱敏错误由此重建。 */
export class SolError extends Error {
  code;
  details;
  constructor(code, message, details) {
    super(message);
    this.name = "SolError";
    this.code = code;
    this.details = details;
  }
}
export function fromBridgeError(error) {
  return new SolError(error.code, error.message, error.details);
}
export function cancelledError() {
  return new SolError("CANCELLED", "调用已取消");
}
export function timeoutError() {
  return new SolError("TIMEOUT", "调用超时");
}
/** 不依赖 @tauri-apps/api：插件只需要宿主注入的内部 invoke。 */
export function resolveInvoke() {
  const internals = globalThis.__TAURI_INTERNALS__;
  return typeof internals?.invoke === "function" ? internals.invoke.bind(internals) : null;
}
export function isBridgeResponse(value) {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value;
  return typeof candidate.requestId === "string" && typeof candidate.ok === "boolean";
}
export function nextRequestId() {
  const crypto = globalThis.crypto;
  if (crypto && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `req-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}
