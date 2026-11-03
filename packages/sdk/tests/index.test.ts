import { describe, expect, it, vi } from "vite-plus/test";
import {
  SolError,
  isBridgeResponse,
  nextRequestId,
  runtime,
  sol,
  SDK_VERSION,
  API_VERSION,
} from "../src/index.ts";
import { bridge } from "../src/bridge.ts";

function context(invocationId: string, commandCode = "echo") {
  return {
    invocationId,
    sessionId: "session-1",
    commandId: "dev.test:echo",
    commandCode,
    query: "hello",
    trigger: "launcher" as const,
  };
}

describe("Sol SDK 桥", () => {
  it("确认框持续等待用户选择，不触发普通请求超时", async () => {
    vi.useFakeTimers();
    try {
      let respond!: (value: unknown) => void;
      const invoke = vi.fn().mockReturnValue(
        new Promise((resolve) => {
          respond = resolve;
        }),
      );
      vi.stubGlobal("__TAURI_INTERNALS__", { invoke });
      const answer = sol.ui.confirm({ title: "测试", message: "等待用户" });
      await vi.advanceTimersByTimeAsync(120_001);
      expect(bridge.pending).toBe(1);
      expect(invoke).toHaveBeenCalledTimes(1);
      respond({ requestId: "r", ok: true, result: true });
      await expect(answer).resolves.toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it("握手上报实际 SDK 和 API 版本", async () => {
    const invoke = vi.fn().mockResolvedValue({ requestId: "r", ok: true, result: null });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });
    await sol.commands.ready();
    expect(invoke).toHaveBeenCalledWith(
      "plugin_bridge",
      expect.objectContaining({
        request: expect.objectContaining({
          method: "commands.ready",
          params: {
            handlers: [],
            apiVersion: API_VERSION,
            sdkVersion: SDK_VERSION,
          },
        }),
      }),
    );
    expect(API_VERSION).toBe(2);
    expect(SDK_VERSION).toBe("0.1.0");
  });

  it("重建宿主错误并保留错误码", async () => {
    const invoke = vi.fn().mockResolvedValue({
      requestId: "r1",
      ok: false,
      error: { code: "PERMISSION_DENIED", message: "未授权" },
    });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });

    await expect(sol.settings.get()).rejects.toMatchObject({
      code: "PERMISSION_DENIED",
      message: "未授权",
    });
    expect(invoke).toHaveBeenCalledWith(
      "plugin_bridge",
      expect.objectContaining({
        request: expect.objectContaining({ method: "settings.get" }),
      }),
    );
  });

  it("超时后中止调用并通知宿主", async () => {
    const invoke = vi.fn().mockImplementation((_command, args) => {
      if (args.request.method === "cancel") {
        return Promise.resolve({ requestId: "x", ok: true, result: null });
      }
      return new Promise(() => undefined);
    });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });

    await expect(sol.host.getInfo({ timeoutMs: 5 })).rejects.toMatchObject({ code: "TIMEOUT" });
    expect(invoke).toHaveBeenCalledWith(
      "plugin_bridge",
      expect.objectContaining({
        request: expect.objectContaining({ method: "cancel" }),
      }),
    );
  });

  it("script 桥直接返回宿主响应且不依赖浏览器计时器", async () => {
    const invoke = vi.fn().mockReturnValue({
      requestId: "script-1",
      ok: true,
      result: { platform: "windows" },
    });
    vi.stubGlobal("__SOL_SCRIPT_BRIDGE__", { invoke });

    await expect(sol.host.getInfo()).resolves.toEqual({ platform: "windows" });
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "host.info",
        params: {},
      }),
    );
    vi.unstubAllGlobals();
  });

  it("取消信号不会把 AbortSignal 序列化给宿主", async () => {
    const controller = new AbortController();
    const invoke = vi.fn().mockImplementation((_command, args) => {
      if (args.request.method === "cancel") {
        return Promise.resolve({ requestId: "x", ok: true, result: null });
      }
      return new Promise(() => undefined);
    });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });

    const pending = sol.host.getInfo({ signal: controller.signal, timeoutMs: 5000 });
    controller.abort();
    await expect(pending).rejects.toMatchObject({ code: "CANCELLED" });
    expect(JSON.stringify(invoke.mock.calls[0]?.[1])).not.toContain("AbortSignal");
  });

  it("响应校验与错误构造保持稳定", () => {
    expect(isBridgeResponse({ requestId: "1", ok: true })).toBe(true);
    expect(isBridgeResponse({ ok: true })).toBe(false);
    expect(nextRequestId()).not.toBe(nextRequestId());
    const error = new SolError("NOT_FOUND", "缺失", { field: "items" });
    expect(error).toBeInstanceOf(Error);
    expect(error.details).toEqual({ field: "items" });
    expect(bridge.pending).toBe(0);
  });

  it("action 完成后按 handler 回传结果", async () => {
    const invoke = vi.fn().mockResolvedValue({ requestId: "r", ok: true, result: null });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });
    const unregister = runtime.register("echo", (ctx) => ({ data: { query: ctx.query } }));
    await runtime.dispatch({ type: "invoke", context: context("inv-1") });
    expect(invoke).toHaveBeenCalledWith(
      "plugin_bridge",
      expect.objectContaining({
        request: expect.objectContaining({
          method: "commands.complete",
          invocationId: "inv-1",
          params: { data: { query: "hello" } },
        }),
      }),
    );
    unregister();
    await runtime.dispatch({ type: "dispose" });
  });

  it("新调用替换旧调用并触发 replaced 清理", async () => {
    const events: string[] = [];
    const controllers: AbortSignal[] = [];
    const offEnter = runtime.onEnter((ctx) => {
      events.push(`enter:${ctx.invocationId}`);
      controllers.push(ctx.signal);
    });
    const offLeave = runtime.onLeave((reason) => events.push(`leave:${reason}`));
    await runtime.dispatch({ type: "enter", context: context("inv-1") });
    await runtime.dispatch({ type: "enter", context: context("inv-2") });
    expect(events).toEqual(["enter:inv-1", "leave:replaced", "enter:inv-2"]);
    expect(controllers[0]?.aborted).toBe(true);
    expect(controllers[1]?.aborted).toBe(false);
    offEnter();
    offLeave();
    await runtime.dispatch({ type: "dispose" });
  });

  it("订阅清理后不再收到配置与子输入事件", async () => {
    const seen: string[] = [];
    const offSettings = sol.settings.onChange(() => seen.push("settings"));
    const offSub = sol.ui.onSubInput(() => seen.push("sub"));
    await runtime.dispatch({
      type: "settings-changed",
      snapshot: { revision: 2, values: {} },
    });
    await runtime.dispatch({
      type: "sub-input",
      event: { value: "x", event: "change" },
    });
    expect(seen).toEqual(["settings", "sub"]);
    offSettings();
    offSub();
    await runtime.dispatch({
      type: "settings-changed",
      snapshot: { revision: 3, values: {} },
    });
    expect(seen).toEqual(["settings", "sub"]);
  });
});
