import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vite-plus/test";
import { sol, SolError } from "../index.js";
import { call } from "../core/bridge.js";
import type { Transport, BridgeRequest } from "../core/transport.js";
import { encodeBase64, decodeBase64 } from "../utils/base64.js";

let events: ((event: { type: string; payload: unknown }) => void)[];
let invoke: Mock<Transport["invoke"]>;
beforeEach(() => {
  events = [];
  invoke = vi.fn<Transport["invoke"]>((request: BridgeRequest) => ({
    requestId: request.requestId,
    ok: true,
    result: null,
  }));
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

describe("SDK 桥", () => {
  it("程序调用将期限交给宿主，同步 script 桥也能终止超时目标", async () => {
    await sol.commands.call(
      "com.example.target:run",
      { args: { value: 1 } },
      { invocationId: "captured", timeoutMs: 125.9 },
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "commands.call",
        invocationId: "captured",
        timeoutMs: 125,
      }),
    );
    await sol.commands.open(
      "com.example.target:view",
      {},
      { invocationId: "captured", timeoutMs: 999999 },
    );
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "commands.open", timeoutMs: 120000 }),
    );
  });
  it("http.stream 复用 http.request 并携带 timeoutMs，默认 120000，上限 300000", async () => {
    invoke.mockImplementation((request: BridgeRequest) => ({
      requestId: request.requestId,
      ok: true,
      result: { status: 200, headers: {}, body: "" },
    }));
    await sol.http.stream({ url: "https://api.example/sse", stream: true });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 120000 }),
    );
    expect(invoke.mock.calls.at(-1)![0].params).toMatchObject({
      request: { url: "https://api.example/sse", stream: true },
    });
    await sol.http.stream({ url: "https://api.example/sse", stream: true }, { timeoutMs: 999_999 });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 300000 }),
    );
    // 非流式 http.request 行为不变：不转发 timeoutMs，期限仍由 SDK 本地 30s 默认控制。
    await sol.http.request({ url: "https://api.example/plain" });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({
        method: "http.request",
        params: { request: { url: "https://api.example/plain" } },
      }),
    );
    expect(invoke.mock.calls.at(-1)![0].timeoutMs).toBeUndefined();
  });
  it("http.request 携带 stream:true 时使用流式期限而不是非流式 30s", async () => {
    invoke.mockImplementation((request: BridgeRequest) => ({
      requestId: request.requestId,
      ok: true,
      result: { status: 200, headers: {}, body: "data: [DONE]\n\n" },
    }));
    await sol.http.request({ url: "https://api.example/sse", stream: true });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 120000 }),
    );
    await sol.http.request({ url: "https://api.example/sse", stream: true, timeoutMs: 120_000 });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 120000 }),
    );
    await sol.http.request({ url: "https://api.example/sse", stream: true }, { timeoutMs: 45_000 });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.request", timeoutMs: 45000 }),
    );
    // 非流式仍为 30s 本地期限且不向宿主转发 timeoutMs。
    await sol.http.request({ url: "https://api.example/plain" });
    expect(invoke.mock.calls.at(-1)![0].timeoutMs).toBeUndefined();

    // 30s 时不取消；只有到达流式期限才发送 bridge.cancel。
    vi.useFakeTimers();
    invoke.mockClear();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel"
        ? { requestId: request.requestId, ok: true, result: null }
        : new Promise(() => {}),
    );
    const pending = sol.http.request({ url: "https://api.example/sse", stream: true });
    const rejected = expect(pending).rejects.toMatchObject({ code: "TIMEOUT" });
    await vi.advanceTimersByTimeAsync(30_000);
    expect(invoke.mock.calls.some(([request]) => request.method === "bridge.cancel")).toBe(false);
    await vi.advanceTimersByTimeAsync(90_000);
    await rejected;
    expect(invoke.mock.calls[0]![0]).toMatchObject({
      method: "http.request",
      timeoutMs: 120000,
    });
    expect(invoke.mock.calls.at(-1)![0]).toMatchObject({ method: "bridge.cancel" });
  });
  it("公共入口不要求 DOM 或 Tauri，缺少会话调用返回明确错误", async () => {
    vi.unstubAllGlobals();
    await expect(sol.host.getInfo()).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
  });
  it("重建宿主权限错误为 SolError", async () => {
    invoke.mockImplementation((request: BridgeRequest) => ({
      requestId: request.requestId,
      ok: false,
      error: { code: "PERMISSION_DENIED", message: "未授权" },
    }));
    const error = await sol.clipboard
      .writeText("secret", { invocationId: "captured" })
      .catch((error: unknown) => error);
    expect(error).toBeInstanceOf(SolError);
    expect(error).toMatchObject({ code: "PERMISSION_DENIED" });
  });
  it("业务请求只携带调用方捕获的 invocation，不借用全局最新上下文", async () => {
    await sol.clipboard.writeText("original", { invocationId: "old" });
    expect(invoke.mock.calls[0]![0]).toMatchObject({
      invocationId: "old",
      method: "clipboard.writeText",
      params: { text: "original" },
    });
    await sol.clipboard.writeText("another");
    expect(invoke.mock.calls[1]![0].invocationId).toBeUndefined();
  });
  it("拒绝串线响应，并在预取消时不发送请求", async () => {
    invoke.mockReturnValue({ requestId: "different", ok: true, result: "wrong" });
    await expect(call("test")).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
    invoke.mockClear();
    const controller = new AbortController();
    controller.abort();
    await expect(call("test", {}, { signal: controller.signal })).rejects.toMatchObject({
      code: "CANCELLED",
    });
    expect(invoke).not.toHaveBeenCalled();
  });
  it("取消和超时通知宿主，迟到响应不兑现已经结束的请求", async () => {
    vi.useFakeTimers();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel"
        ? { requestId: request.requestId, ok: true, result: null }
        : new Promise(() => {}),
    );
    const request = call("test", {}, { timeoutMs: 10 });
    const rejected = expect(request).rejects.toMatchObject({ code: "TIMEOUT" });
    await vi.advanceTimersByTimeAsync(10);
    await rejected;
    expect(invoke.mock.calls.at(-1)![0]).toMatchObject({ method: "bridge.cancel" });
  });
  it("取消通知同步失败时仍结束原调用", async () => {
    invoke.mockImplementation((request: BridgeRequest) => {
      if (request.method === "bridge.cancel") throw new Error("transport closed");
      return new Promise(() => {});
    });
    const controller = new AbortController();
    const pending = call("test", {}, { signal: controller.signal });
    const cancelled = expect(pending).rejects.toMatchObject({ code: "CANCELLED" });
    await Promise.resolve();
    controller.abort();
    await cancelled;
  });
  it("发送前取消不会再执行业务请求", async () => {
    const controller = new AbortController();
    const pending = call("test", {}, { signal: controller.signal });
    controller.abort();
    await expect(pending).rejects.toMatchObject({ code: "CANCELLED" });
    expect(invoke.mock.calls.some(([request]) => request.method === "test")).toBe(false);
  });
  it.each(["ui.confirm", "files.select", "assets.export", "http.authorize"])(
    "%s 等待用户操作，显式超时仍有效",
    async (method) => {
      vi.useFakeTimers();
      invoke.mockImplementation((request: BridgeRequest) =>
        request.method === "bridge.cancel"
          ? { requestId: request.requestId, ok: true, result: null }
          : new Promise(() => {}),
      );
      const controller = new AbortController();
      const pending = call(method, {}, { signal: controller.signal });
      const cancelled = expect(pending).rejects.toMatchObject({ code: "CANCELLED" });
      await vi.advanceTimersByTimeAsync(60_000);
      expect(invoke).toHaveBeenCalledTimes(1);
      controller.abort();
      await cancelled;
      const timed = call(method, {}, { timeoutMs: 10 });
      const rejected = expect(timed).rejects.toMatchObject({ code: "TIMEOUT" });
      await vi.advanceTimersByTimeAsync(10);
      await rejected;
    },
  );
  it("复用的新输入取消旧 signal，同次 onEnter 多订阅共用 signal", () => {
    const first = vi.fn(),
      second = vi.fn();
    const unsubscribe = sol.lifecycle.onEnter(first);
    const unsubscribeSecond = sol.lifecycle.onEnter(second);
    const enter = (id: string) => {
      for (const event of events)
        event({
          type: "enter",
          payload: {
            invocationId: id,
            sessionId: "session",
            commandId: "command",
            commandCode: "code",
            query: " raw ",
            trigger: "launcher",
          },
        });
    };
    enter("one");
    expect(first.mock.calls[0]![0].signal).toBe(second.mock.calls[0]![0].signal);
    expect(first.mock.calls[0]![0].signal.aborted).toBe(false);
    enter("two");
    expect(first.mock.calls[0]![0].signal.aborted).toBe(true);
    expect(first.mock.calls[1]![0].query).toBe(" raw ");
    unsubscribe();
    unsubscribe();
    unsubscribeSecond();
    expect(events).toHaveLength(0);
  });
  it("window.create 仅传递当前指令的新窗口参数", async () => {
    await sol.window.create();
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "window.create", params: {} }),
    );
    const args = { file: "notes.md" };
    await sol.window.create({ args }, { invocationId: "current" });
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({
        method: "window.create",
        params: { args },
        invocationId: "current",
      }),
    );
  });
  it("script 下 UI 专属方法明确失败", async () => {
    vi.stubGlobal("__SOL_TRANSPORT__", { kind: "script", invoke, subscribe: () => () => {} });
    await expect(sol.window.create()).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
    await expect(sol.window.detach()).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
    expect(() => sol.window.onStateChange(() => {})).toThrow("此 API 需要页面会话");
    expect(() => sol.window.onContextMenu(() => {})).toThrow("此 API 需要页面会话");
    expect(() => sol.input.onKeyActivity(() => {})).toThrow("此 API 需要页面会话");
    expect(() => sol.input.onMouseActivity(() => {})).toThrow("此 API 需要页面会话");
    expect(invoke).not.toHaveBeenCalled();
  });
  it("process.exec 支持最长 600s 超时且 NaN 超时回退默认值", async () => {
    vi.useFakeTimers();
    invoke.mockImplementation((request: BridgeRequest) =>
      request.method === "bridge.cancel"
        ? { requestId: request.requestId, ok: true, result: null }
        : new Promise(() => {}),
    );
    const pending = sol.process.exec({ token: "dir-1", command: "sleep 300", timeoutMs: 300_000 });
    const rejected = expect(pending).rejects.toMatchObject({ code: "TIMEOUT" });
    await vi.advanceTimersByTimeAsync(300_000);
    expect(invoke.mock.calls.some(([request]) => request.method === "bridge.cancel")).toBe(false);
    await vi.advanceTimersByTimeAsync(2_000);
    await rejected;

    invoke.mockClear();
    const nanPending = call("test", {}, { timeoutMs: Number.NaN });
    const nanRejected = expect(nanPending).rejects.toMatchObject({ code: "TIMEOUT" });
    await vi.advanceTimersByTimeAsync(29_999);
    expect(invoke.mock.calls.some(([request]) => request.method === "bridge.cancel")).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await nanRejected;
  });
  it("并发 script 调用各自维护独立 signal 互不中断，且保留普通 Error 信息", async () => {
    const sent: unknown[] = [];
    const scriptEvents: ((event: { type: string; payload: unknown }) => void)[] = [];
    vi.stubGlobal("__SOL_TRANSPORT__", {
      kind: "script",
      invoke,
      send: (msg: unknown) => sent.push(msg),
      subscribe: (cb: (event: { type: string; payload: unknown }) => void) => {
        scriptEvents.push(cb);
        return () => {};
      },
    });
    const signals: AbortSignal[] = [];
    let releaseFirst!: () => void;
    const unregSlow = sol.commands.register("slow", async (ctx) => {
      signals.push(ctx.signal);
      await new Promise<void>((resolve) => {
        releaseFirst = resolve;
      });
      return { data: ctx.signal.aborted };
    });
    const unregFail = sol.commands.register("fail", () => {
      throw new Error("boom detail");
    });
    await sol.commands.ready();
    for (const cb of scriptEvents) {
      cb({
        type: "invoke",
        payload: {
          handler: "slow",
          context: {
            invocationId: "inv-a",
            sessionId: "s",
            commandId: "c",
            commandCode: "slow",
            query: "",
            trigger: "launcher",
            locale: "zh-CN",
          },
        },
      });
      cb({
        type: "invoke",
        payload: {
          handler: "fail",
          context: {
            invocationId: "inv-b",
            sessionId: "s",
            commandId: "c",
            commandCode: "fail",
            query: "",
            trigger: "launcher",
            locale: "zh-CN",
          },
        },
      });
    }
    await Promise.resolve();
    expect(signals[0]?.aborted).toBe(false);
    releaseFirst();
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(sent).toContainEqual({
      type: "error",
      invocationId: "inv-b",
      error: { code: "IO_ERROR", message: "boom detail" },
    });
    expect(sent).toContainEqual({
      type: "complete",
      invocationId: "inv-a",
      result: { data: false },
    });
    unregSlow();
    unregFail();
  });
  it("base64 工具保留所有字节", () => {
    const bytes = new Uint8Array([0, 1, 127, 128, 254, 255]);
    expect(decodeBase64(encodeBase64(bytes))).toEqual(bytes);
  });
  it("资产读写通过 Uint8Array 通道传递，不序列化到普通 JSON 桥", async () => {
    const bytes = new Uint8Array([0, 1, 128, 255]);
    const invokeBinary = vi.fn((request: BridgeRequest, _body: Uint8Array) => ({
      requestId: request.requestId,
      ok: true as const,
      result: request.method === "assets.read" ? bytes : { assetId: "image" },
    }));
    vi.stubGlobal("__SOL_TRANSPORT__", {
      kind: "ui",
      invoke,
      invokeBinary,
      subscribe: () => () => {},
    });
    expect(await sol.assets.read("asset")).toBe(bytes);
    await sol.assets.createImage({ bytes, mimeType: "image/png" });
    expect(invokeBinary.mock.calls[1]![0]).toMatchObject({
      method: "assets.createImage",
      params: { mimeType: "image/png" },
    });
    expect(invokeBinary.mock.calls[1]![1]).toBe(bytes);
    expect(invoke).not.toHaveBeenCalled();
  });
  it("文件二进制读取通过 Uint8Array 通道传递，不走普通 JSON 桥", async () => {
    const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    const invokeBinary = vi.fn((request: BridgeRequest, _body: Uint8Array) => ({
      requestId: request.requestId,
      ok: true as const,
      result: pngBytes,
    }));
    vi.stubGlobal("__SOL_TRANSPORT__", {
      kind: "ui",
      invoke,
      invokeBinary,
      subscribe: () => () => {},
    });
    expect(await sol.files.readBinary("file-token", "assets/logo.png")).toBe(pngBytes);
    expect(invokeBinary).toHaveBeenCalledTimes(1);
    expect(invokeBinary.mock.calls[0]![0]).toMatchObject({
      method: "files.readBinary",
      params: { pathToken: "file-token", relativePath: "assets/logo.png" },
    });
    expect(invoke).not.toHaveBeenCalled();
  });
  it("创建子目录走 files.mkdir 文本桥请求", async () => {
    invoke.mockImplementation((request: BridgeRequest) => ({
      requestId: request.requestId,
      ok: true,
      result: null,
    }));
    await sol.files.mkdir("dir-token", "src/components", { invocationId: "inv-1" });
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "files.mkdir",
        invocationId: "inv-1",
        params: { pathToken: "dir-token", relativePath: "src/components" },
      }),
    );
  });
  it("释放媒体 URL 只回收对应租约且重复调用安全", async () => {
    invoke.mockImplementation((request: BridgeRequest) => ({
      requestId: request.requestId,
      ok: true,
      result: request.method === "assets.getUrl" ? { url: "controlled-url", token: "lease" } : null,
    }));
    const url = await sol.assets.getUrl("asset");
    expect(url.url).toBe("controlled-url");
    url.release();
    url.release();
    await Promise.resolve();
    expect(invoke.mock.calls.map(([request]) => request.method)).toEqual([
      "assets.getUrl",
      "assets.releaseUrl",
    ]);
    expect(invoke.mock.calls[1]![0].params).toEqual({ token: "lease" });
  });
  it("http 授权状态与授权请求使用对应桥方法", async () => {
    await sol.http.getAuthStatus();
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "http.getStatus", params: {} }),
    );
    await sol.http.authorize();
    expect(invoke).toHaveBeenLastCalledWith(
      expect.objectContaining({ method: "http.authorize", params: {} }),
    );
  });
});
