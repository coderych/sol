import type { CallOptions, HttpRequest, HttpStreamEvent, Unsubscribe } from "@sol/core";
import { transport } from "./transport.js";
import { asSolError, SolError } from "./errors.js";

let nextRequest = 0;
const DEFAULT_TIMEOUT_MS = 30000;
const DEFAULT_MAX_TIMEOUT_MS = 120000;
const PROCESS_EXEC_MAX_TIMEOUT_MS = 600000;
const STREAM_TIMEOUT_MS = 120000;
const STREAM_MIN_TIMEOUT_MS = 1000;
const STREAM_MAX_TIMEOUT_MS = 300000;
const USER_WAIT_METHODS = [
  "ui.confirm",
  "files.select",
  "files.selectSave",
  "assets.export",
  "http.authorize",
  "schedule.request",
];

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

/**
 * 流式调用的有效总超时：`request.timeoutMs ?? options.timeoutMs ?? 120000`，夹在 1000..300000。
 * 该值同时作为 SDK 本地期限和桥 request 的 `timeoutMs`，宿主按同一期限执行。
 */
function finiteTimeout(value: number | undefined, fallback: number): number {
  return value !== undefined && Number.isFinite(value) ? value : fallback;
}

export function streamingTimeoutMs(
  request: Pick<HttpRequest, "timeoutMs"> | undefined,
  options: CallOptions,
): number {
  const ms = finiteTimeout(request?.timeoutMs ?? options.timeoutMs, STREAM_TIMEOUT_MS);
  return Math.max(STREAM_MIN_TIMEOUT_MS, Math.min(Math.floor(ms), STREAM_MAX_TIMEOUT_MS));
}

/**
 * 流式调用：先订阅增量事件，再以固定 requestId 发起请求，结束（resolve/reject）后取消订阅。
 * 增量只负责边到边显示，最终一致性以 resolve 的完整结果为准。
 * 期限不按方法名推断：仅当 `params.request.stream === true` 时使用流式期限。
 */
export async function performStreaming<T>(
  method: string,
  params: unknown,
  options: CallOptions = {},
  onEvent?: (data: string) => void,
): Promise<T> {
  if (options.signal?.aborted) throw new SolError("CANCELLED", "调用已取消");
  const request = requestOf(params);
  const timeoutMs = request?.stream === true ? streamingTimeoutMs(request, options) : undefined;
  const requestId = `sdk-${++nextRequest}`;
  const unsubscribe = onEvent
    ? on<HttpStreamEvent>("http-stream", (event) => {
        if (event?.requestId !== requestId) return;
        if (!Array.isArray(event.events)) return;
        for (const data of event.events) {
          try {
            onEvent(data);
          } catch {
            // 单个回调异常不得中断事件分发；增量仅用于展示，最终结果以 body 为准。
          }
        }
      })
    : undefined;
  try {
    return await perform<T>(method, params, options, undefined, { requestId, timeoutMs });
  } finally {
    unsubscribe?.();
  }
}

function clampTimeout(value: number | undefined, fallback: number, cap: number): number {
  const ms = finiteTimeout(value, fallback);
  return Math.max(0, Math.min(Math.floor(ms), cap));
}

function requestOf(params: unknown): Partial<HttpRequest> | undefined {
  return (params as { request?: Partial<HttpRequest> } | null | undefined)?.request;
}

/**
 * 按方法推断期限。`http.request` 携带 `stream:true` 时同样使用流式期限，
 * `process.exec` 允许最高 600s 期限，与宿主 exec 限制保持一致。
 */
function deadlines(
  method: string,
  params: unknown,
  options: CallOptions,
): { timerMs?: number; forwardMs?: number } {
  if (method === "commands.open" || method === "commands.call") {
    const ms = clampTimeout(options.timeoutMs, DEFAULT_TIMEOUT_MS, DEFAULT_MAX_TIMEOUT_MS);
    return { timerMs: ms, forwardMs: ms };
  }
  if (method === "process.exec") {
    const paramTimeout = (params as { timeoutMs?: number } | null | undefined)?.timeoutMs;
    const ms = clampTimeout(
      options.timeoutMs ?? paramTimeout,
      DEFAULT_MAX_TIMEOUT_MS,
      PROCESS_EXEC_MAX_TIMEOUT_MS,
    );
    return { timerMs: ms };
  }
  if (method === "http.request") {
    const request = requestOf(params);
    if (request?.stream === true) {
      const ms = streamingTimeoutMs(request, options);
      return { timerMs: ms, forwardMs: ms };
    }
  }
  if (options.timeoutMs !== undefined || !USER_WAIT_METHODS.includes(method))
    return {
      timerMs: clampTimeout(options.timeoutMs, DEFAULT_TIMEOUT_MS, DEFAULT_MAX_TIMEOUT_MS),
    };
  return {};
}

interface PerformOverrides {
  requestId?: string;
  /** 流式调用的显式期限（已 clamp）；给定时代替按方法名推断的期限。 */
  timeoutMs?: number;
}

async function perform<T>(
  method: string,
  params: unknown,
  options: CallOptions,
  bytes?: Uint8Array,
  overrides: PerformOverrides = {},
): Promise<T> {
  if (options.signal?.aborted) throw new SolError("CANCELLED", "调用已取消");
  const requestId = overrides.requestId ?? `sdk-${++nextRequest}`;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let abort: (() => void) | undefined;
  const deadline =
    overrides.timeoutMs !== undefined
      ? { timerMs: overrides.timeoutMs, forwardMs: overrides.timeoutMs }
      : deadlines(method, params, options);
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
      if (deadline.timerMs !== undefined)
        timer = setTimeout(() => cancel("TIMEOUT"), deadline.timerMs);
    });
    const response = await Promise.race([
      Promise.resolve().then(() => {
        if (options.signal?.aborted) throw new SolError("CANCELLED", "调用已取消");
        const request = {
          requestId,
          invocationId: options.invocationId,
          method,
          params,
          ...(deadline.forwardMs !== undefined ? { timeoutMs: deadline.forwardMs } : {}),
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
