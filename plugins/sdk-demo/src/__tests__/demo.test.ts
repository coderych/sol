// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, type App } from "vue";
import { sol } from "@sol/sdk";
import { eventMethods, scriptMethods, useDemo } from "../demo";

let app: App;
let root: HTMLDivElement;
let demo: ReturnType<typeof useDemo>;
const invoke = vi.fn();
beforeEach(() => {
  invoke
    .mockReset()
    .mockImplementation((request) => ({ requestId: request.requestId, ok: true, result: null }));
  vi.stubGlobal("__SOL_TRANSPORT__", { kind: "ui", invoke, subscribe: () => () => {} });
  root = document.createElement("div");
  app = createApp({
    setup() {
      demo = useDemo();
      return () => null;
    },
  });
  app.mount(root);
});
afterEach(() => {
  app.unmount();
  vi.unstubAllGlobals();
});

describe("SDK 全能力演示", () => {
  it("公开 SDK 每个方法都有演示或事件入口", () => {
    function methods(object: object, prefix = ""): string[] {
      return Object.entries(object).flatMap(([key, value]) =>
        typeof value === "function" ? [prefix + key] : methods(value, prefix + key + "."),
      );
    }
    expect(
      [...demo.actions.map((action) => action.id), ...eventMethods, ...scriptMethods].sort(),
    ).toEqual(methods(sol).sort());
  });
  it("页面初始化只握手，不执行系统、文件、网络或剪贴板操作", () => {
    expect(invoke.mock.calls.map(([request]) => request.method)).toEqual(["commands.ready"]);
  });
  it("取消确认后不触发系统操作", async () => {
    invoke.mockImplementation((request) => ({
      requestId: request.requestId,
      ok: true,
      result: false,
    }));
    await demo.run(demo.actions.find((action) => action.id === "system.run")!);
    expect(invoke.mock.calls.map(([request]) => request.method)).not.toContain("system.run");
    expect(demo.output.value).toBe("已取消");
  });
  it("读取密钥只返回是否存在和长度", async () => {
    invoke.mockImplementation((request) => ({
      requestId: request.requestId,
      ok: true,
      result: "private-demo-secret",
    }));
    await demo.run(demo.actions.find((action) => action.id === "settings.getSecret")!);
    expect(JSON.parse(demo.output.value)).toEqual({ exists: true, length: 19 });
    expect(demo.output.value + demo.events.value.join(" ")).not.toContain("private-demo-secret");
  });
  it("权限拒绝保留 SDK 错误码，并释放忙碌状态", async () => {
    invoke.mockImplementation((request) => ({
      requestId: request.requestId,
      ok: false,
      error: { code: "PERMISSION_DENIED", message: "需要授权" },
    }));
    await demo.run(demo.actions.find((action) => action.id === "developer.validate")!);
    expect(demo.error.value).toContain("INVALID_ARGUMENT");
    await demo.run(demo.actions.find((action) => action.id === "network.interfaces")!);
    expect(demo.error.value).toBe("PERMISSION_DENIED: 需要授权");
    expect(demo.busy.value).toBe("");
  });
});
