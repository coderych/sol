import type { CallOptions, Unsubscribe } from "@sol/core";
import { transport } from "./transport.js";
import { asSolError, SolError } from "./errors.js";

let nextRequest = 0;
export async function call<T>(
  method: string,
  params: unknown = {},
  options: CallOptions = {},
): Promise<T> {
  return perform<T>(method, params, options);
}

export async function callBinary<T>(
  method: string,
  params: unknown,
  bytes: Uint8Array,
  options: CallOptions = {},
): Promise<T> {
  return perform<T>(method, params, options, bytes);
}

async function perform<T>(
  method: string,
  params: unknown,
  options: CallOptions,
  bytes?: Uint8Array,
): Promise<T> {
  if (options.signal?.aborted) throw new SolError("CANCELLED", "调用已取消");
  const requestId = `sdk-${++nextRequest}`;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let abort: (() => void) | undefined;
  const bridge = transport();
  try {
    const cancelled = new Promise<never>((_, reject) => {
      const cancel = (code: "CANCELLED" | "TIMEOUT") => {
        void Promise.resolve()
          .then(() =>
            bridge.invoke({
              requestId: `${requestId}-cancel`,
              method: "bridge.cancel",
              params: { requestId },
            }),
          )
          .catch(() => {});
        reject(new SolError(code, code === "TIMEOUT" ? "调用超时" : "调用已取消"));
      };
      abort = () => cancel("CANCELLED");
      options.signal?.addEventListener("abort", abort, { once: true });
      if (
        options.timeoutMs !== undefined ||
        !["ui.confirm", "files.select", "developer.register", "assets.export"].includes(method)
      )
        timer = setTimeout(() => cancel("TIMEOUT"), Math.min(options.timeoutMs ?? 30000, 120000));
    });
    const response = await Promise.race([
      Promise.resolve().then(() => {
        if (options.signal?.aborted) throw new SolError("CANCELLED", "调用已取消");
        const request = {
          requestId,
          invocationId: options.invocationId,
          method,
          params,
          ...(["commands.open", "commands.call", "screen.select"].includes(method)
            ? { timeoutMs: Math.max(0, Math.min(Math.floor(options.timeoutMs ?? 30000), 120000)) }
            : {}),
        };
        if (bytes !== undefined) {
          if (!bridge.invokeBinary)
            throw new SolError("UNSUPPORTED_PLATFORM", "宿主未提供二进制通道");
          return bridge.invokeBinary(request, bytes);
        }
        return bridge.invoke(request);
      }),
      cancelled,
    ]);
    if (response.requestId !== requestId)
      throw new SolError("INVALID_CONTEXT", "桥响应与请求不一致");
    if (!response.ok) throw asSolError(response.error);
    return response.result as T;
  } catch (error) {
    throw asSolError(error);
  } finally {
    clearTimeout(timer);
    if (abort) options.signal?.removeEventListener("abort", abort);
  }
}

export function on<T>(type: string, callback: (payload: T) => void): Unsubscribe {
  let active = true;
  const unsubscribe = transport().subscribe((event) => {
    if (active && event.type === type) callback(event.payload as T);
  });
  return () => {
    if (active) {
      active = false;
      unsubscribe();
    }
  };
}
