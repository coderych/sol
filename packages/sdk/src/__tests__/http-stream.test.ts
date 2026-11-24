import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vite-plus/test";
import { sol } from "../index.js";
import type { Transport, BridgeRequest } from "../core/transport.js";

let events: ((event: { type: string; payload: unknown }) => void)[];
let invoke: Mock<Transport["invoke"]>;

function emit(type: string, payload: unknown): void {
  for (const handler of events) handler({ type, payload });
}

function ok(request: BridgeRequest, result: unknown = { status: 200, headers: {}, body: "" }) {
  return { requestId: request.requestId, ok: true as const, result };
}

beforeEach(() => {
  events = [];
  invoke = vi.fn<Transport["invoke"]>((request: BridgeRequest) => ok(request));
  const transport: Transport = {
    kind: "ui",
    invoke,
    subscribe: (callback) => {
      events.push(callback);
      return () => {
        events = events.filter((handler) => handler !== callback);
      };
    },
  };
  vi.stubGlobal("__SOL_TRANSPORT__", transport);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("http.stream", () => {
  it("复用 http.request 桥方法，在调用前订阅，并按 requestId 投递事件", async () => {
    invoke.mockImplementation((request: BridgeRequest) => {
      // invoke 内部同步推送：订阅晚于 invoke 时首个事件会丢失。
      if (request.method === "http.request") {
        emit("http-stream", { requestId: request.requestId, events: ['{"delta":"你"}'] });
        emit("http-stream", {
          requestId: request.requestId,
          events: ['{"delta":"好"}', '{"done":true}'],
        });
      }
      return ok(request, { status: 200, headers: {}, body: "data: {...}\n\n" });
    });
    const received: string[] = [];
    const response = await sol.http.stream(
      { url: "https://api.example/v1/chat", method: "POST", stream: true },
      { onEvent: (data) => received.push(data) },
    );
    expect(received).toEqual(['{"delta":"你"}', '{"delta":"好"}', '{"done":true}']);
    expect(response).toEqual({ status: 200, headers: {}, body: "data: {...}\n\n" });
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "http.request",
        params: {
          request: expect.objectContaining({ stream: true, method: "POST" }),
        },
        timeoutMs: 120000,
      }),
    );
    // resolve 后取消订阅。
    expect(events).toHaveLength(0);
  });

  it("忽略其他 requestId 的事件", async () => {
    invoke.mockImplementation((request: BridgeRequest) => {
      if (request.method === "http.request") {
        const id = request.requestId;
        emit("http-stream", { requestId: "sdk-foreign", events: ["foreign-1"] });
        emit("http-stream", { requestId: id, events: ["mine-1"] });
        emit("http-stream", { requestId: "sdk-foreign", events: ["foreign-2"] });
        emit("http-stream", { requestId: id, events: ["mine-2"] });
      }
      return ok(request);
    });
    const received: string[] = [];
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { onEvent: (data) => received.push(data) },
    );
    expect(received).toEqual(["mine-1", "mine-2"]);
  });

  it("resolve 后取消订阅，abort 时发送 bridge.cancel 并拒绝 CANCELLED", async () => {
    const received: string[] = [];
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { onEvent: (data) => received.push(data) },
    );
    expect(events).toHaveLength(0);
    emit("http-stream", { requestId: "sdk-late", events: ["late"] });
    expect(received).toEqual([]);

    invoke.mockClear();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel" ? ok(request, null) : new Promise(() => {}),
    );
    const controller = new AbortController();
    const pending = sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { signal: controller.signal, onEvent: (data) => received.push(data) },
    );
    const rejected = expect(pending).rejects.toMatchObject({ code: "CANCELLED" });
    await Promise.resolve();
    controller.abort();
    await rejected;
    const streamRequest = invoke.mock.calls.find(
      ([request]) => request.method === "http.request",
    )![0];
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({
        method: "bridge.cancel",
        params: { requestId: streamRequest.requestId },
      }),
    );
    // reject 后同样取消订阅。
    expect(events).toHaveLength(0);
  });

  it("http.stream 不使用默认 30s 定时器，使用 timeoutMs ?? 120s 且上限 300s", async () => {
    await sol.http.stream({ url: "https://api.example/v1/chat", stream: true });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 120000 }),
    );
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { timeoutMs: 45_000 },
    );
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 45000 }),
    );
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { timeoutMs: 999_999 },
    );
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 300000 }),
    );

    vi.useFakeTimers();
    invoke.mockClear();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel" ? ok(request, null) : new Promise(() => {}),
    );
    const received: string[] = [];
    const pending = sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      { onEvent: (data) => received.push(data) },
    );
    const rejected = expect(pending).rejects.toMatchObject({ code: "TIMEOUT" });
    expect(events).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(29_999);
    expect(invoke.mock.calls.some(([request]) => request.method === "bridge.cancel")).toBe(false);
    await vi.advanceTimersByTimeAsync(90_001);
    await rejected;
    expect(invoke.mock.calls[0]![0]).toMatchObject({
      method: "http.request",
      timeoutMs: 120000,
    });
    expect(invoke.mock.calls.at(-1)![0]).toMatchObject({ method: "bridge.cancel" });
    // 超时（reject）路径同样取消订阅。
    expect(events).toHaveLength(0);
  });

  it("request.timeoutMs 优先于 options.timeoutMs，并驱动 SDK 期限", async () => {
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true, timeoutMs: 60_000 },
      { timeoutMs: 45_000 },
    );
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 60000 }),
    );
    // 低于下限 1000 的值按 1000 处理。
    await sol.http.stream({ url: "https://api.example/v1/chat", stream: true, timeoutMs: 10 });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 1000 }),
    );

    vi.useFakeTimers();
    invoke.mockClear();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel" ? ok(request, null) : new Promise(() => {}),
    );
    const pending = sol.http.stream({
      url: "https://api.example/v1/chat",
      stream: true,
      timeoutMs: 5_000,
    });
    const rejected = expect(pending).rejects.toMatchObject({ code: "TIMEOUT" });
    await vi.advanceTimersByTimeAsync(4_999);
    expect(invoke.mock.calls.some(([request]) => request.method === "bridge.cancel")).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await rejected;
    expect(invoke.mock.calls[0]![0]).toMatchObject({ method: "http.request", timeoutMs: 5000 });
  });

  it("onEvent 抛错或 events 非数组时不中断后续事件分发", async () => {
    invoke.mockImplementation((request: BridgeRequest) => {
      if (request.method === "http.request") {
        const id = request.requestId;
        emit("http-stream", { requestId: id, events: "not-an-array" });
        emit("http-stream", { requestId: id, events: ["first"] });
        emit("http-stream", { requestId: id, events: ["second", "third"] });
      }
      return ok(request);
    });
    const received: string[] = [];
    await sol.http.stream(
      { url: "https://api.example/v1/chat", stream: true },
      {
        onEvent: (data) => {
          if (data === "first") throw new Error("回调异常");
          received.push(data);
        },
      },
    );
    expect(received).toEqual(["second", "third"]);
    expect(events).toHaveLength(0);
  });
});
