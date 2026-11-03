import {
  SolError,
  cancelledError,
  fromBridgeError,
  isBridgeResponse,
  nextRequestId,
  resolveInvoke,
  timeoutError,
} from "./errors.js";
const DEFAULT_TIMEOUT_MS = 15_000;
/**
 * 宿主桥。身份由 Rust 依据实际 WebView/session 判定，
 * 这里的 pluginId 与 requestId 只用于路由，不构成凭据。
 */
export class Bridge {
  inflight = new Map();
  async call(method, params, options = {}) {
    const invoke = resolveInvoke();
    if (!invoke) {
      throw new SolError("INVALID_CONTEXT", "当前页面不在 Sol 插件 WebView 中");
    }
    if (options.signal?.aborted) {
      throw cancelledError();
    }
    const requestId = nextRequestId();
    const controller = new AbortController();
    this.inflight.set(requestId, controller);
    const abort = () => {
      controller.abort();
      void this.cancel(requestId, options.invocationId);
    };
    options.signal?.addEventListener("abort", abort, { once: true });
    const timeoutMs = Math.max(1, Math.min(options.timeoutMs ?? DEFAULT_TIMEOUT_MS, 120_000));
    let timer;
    try {
      const response = await Promise.race([
        invoke("plugin_bridge", {
          request: {
            requestId,
            invocationId: options.invocationId,
            method,
            params: params ?? {},
          },
        }),
        new Promise((_resolve, reject) => {
          timer = setTimeout(() => {
            reject(timeoutError());
            controller.abort();
            void this.cancel(requestId, options.invocationId);
          }, timeoutMs);
        }),
        new Promise((_resolve, reject) => {
          controller.signal.addEventListener("abort", () => reject(cancelledError()), {
            once: true,
          });
        }),
      ]);
      if (!isBridgeResponse(response)) {
        throw new SolError("INVALID_CONTEXT", "宿主桥返回了无效响应");
      }
      if (!response.ok) {
        throw response.error
          ? fromBridgeError(response.error)
          : new SolError("INVALID_CONTEXT", "宿主桥调用失败");
      }
      return response.result ?? null;
    } finally {
      clearTimeout(timer);
      options.signal?.removeEventListener("abort", abort);
      this.inflight.delete(requestId);
    }
  }
  async cancel(requestId, invocationId) {
    const invoke = resolveInvoke();
    if (!invoke) {
      return;
    }
    try {
      await invoke("plugin_bridge", {
        request: { requestId, invocationId, method: "cancel", params: {} },
      });
    } catch {
      // 取消通知失败不改变本地 Promise 的取消结果。
    }
  }
  get pending() {
    return this.inflight.size;
  }
}
export const bridge = new Bridge();
