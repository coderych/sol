import type { CallOptions, HttpAuthStatus, HttpRequest, HttpResponse } from "@sol/core";
import { call, performStreaming } from "../core/bridge.js";

export interface HttpStreamOptions extends CallOptions {
  /**
   * 每条 SSE 事件回调一次；参数是该事件的 data 内容（不含 "data: " 前缀），
   * JSON 解析由插件负责。增量只用于实时展示，最终结果以 Promise resolve 的 body 为准。
   * 回调抛出的异常会被忽略，不会中断后续事件分发。
   */
  onEvent?: (data: string) => void;
}

export interface HttpAPI {
  request(request: HttpRequest, options?: CallOptions): Promise<HttpResponse>;
  /**
   * 流式请求：复用宿主 `http.request` 桥方法，`params.request.stream === true`。
   * 总超时优先级为 `request.timeoutMs ?? options.timeoutMs ?? 120000`，夹在 1000..300000；
   * 生效值同时作为 SDK 本地期限和桥 request 的 `timeoutMs`，不使用非流式的默认 30s 期限。
   * 空闲超时由 `request.idleTimeoutMs` 交给宿主判定。
   */
  stream(
    request: HttpRequest & { stream: true },
    options?: HttpStreamOptions,
  ): Promise<HttpResponse>;
  getAuthStatus(options?: CallOptions): Promise<HttpAuthStatus>;
  authorize(options?: CallOptions): Promise<HttpAuthStatus>;
}

export const http: HttpAPI = {
  request: (request, options) => call("http.request", { request }, options),
  stream: (request, options) => {
    const { onEvent, ...callOptions } = options ?? {};
    return performStreaming("http.request", { request }, callOptions, onEvent);
  },
  getAuthStatus: (options) => call("http.getStatus", {}, options),
  authorize: (options) => call("http.authorize", {}, options),
};
