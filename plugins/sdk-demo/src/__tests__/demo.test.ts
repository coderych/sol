// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, type App } from "vue";
import { sol } from "@sol/sdk";
import {
  EVENT_METHODS,
  SCENARIO_ACTIONS,
  SCRIPT_METHODS,
  useLabRuntime,
} from "../composables/use-lab-runtime";
import manifest from "../../sol.plugin.json";

let app: App;
let root: HTMLDivElement;
let runtime: ReturnType<typeof useLabRuntime>;
const invoke = vi.fn();

beforeEach(() => {
  invoke
    .mockReset()
    .mockImplementation((request) => ({ requestId: request.requestId, ok: true, result: null }));
  vi.stubGlobal("__SOL_TRANSPORT__", { kind: "ui", invoke, subscribe: () => () => {} });
  root = document.createElement("div");
  app = createApp({
    setup() {
      runtime = useLabRuntime();
      return () => null;
    },
  });
  app.mount(root);
});

afterEach(() => {
  app.unmount();
  vi.unstubAllGlobals();
});

describe("SDK 场景实验室", () => {
  it("公开 SDK 每个方法都有场景演示或事件/脚本入口", () => {
    function methods(object: object, prefix = ""): string[] {
      return Object.entries(object).flatMap(([key, value]) =>
        typeof value === "function" ? [prefix + key] : methods(value, prefix + key + "."),
      );
    }
    expect(
      [...SCENARIO_ACTIONS.map((action) => action.id), ...EVENT_METHODS, ...SCRIPT_METHODS].sort(),
    ).toEqual(methods(sol).sort());
  });

  it("页面初始化只握手，不执行系统、文件、网络或剪贴板操作", () => {
    expect(invoke.mock.calls.map(([request]) => request.method)).toEqual(["commands.ready"]);
  });

  it("权限拒绝保留 SDK 错误码，并释放忙碌状态", async () => {
    invoke.mockImplementation((request) => ({
      requestId: request.requestId,
      ok: false,
      error: { code: "PERMISSION_DENIED", message: "需要授权" },
    }));
    await runtime.runStep("network.interfaces", "列出网卡", () => sol.network.interfaces());
    expect(runtime.error.value).toBe("PERMISSION_DENIED: 需要授权");
    expect(runtime.busy.value).toBe("");
  });

  it("manifest 声明了多场景指令与完整权限", () => {
    const codes = manifest.commands.map((cmd) => cmd.code);
    expect(codes).toEqual(
      expect.arrayContaining([
        "demo",
        "files-lab",
        "media-lab",
        "automation-lab",
        "clipboard-lab",
        "net-sys-lab",
        "dev-lab",
        "echo",
        "child",
        "window-host",
        "window-system",
        "window-custom",
        "window-float",
      ]),
    );
    expect(manifest.permissions).toContain("process:exec");
    expect(manifest.permissions).not.toContain("developer:manage");
  });

  it("settingsSchema 覆盖全部组件类型、布局与嵌套用法", () => {
    interface Field {
      key: string;
      type: string;
      label?: unknown;
      description?: unknown;
      span?: number;
      layout?: string;
      hidden?: boolean;
      fields?: Field[];
      item?: { fields?: Field[] };
    }
    const top = manifest.settingsSchema.fields as Field[];
    const all: Field[] = [];
    const visit = (items: Field[]) => {
      for (const field of items) {
        all.push(field);
        if (field.fields) visit(field.fields);
        if (field.item?.fields) visit(field.item.fields);
      }
    };
    visit(top);

    expect(new Set(all.map((field) => field.type))).toEqual(
      new Set(["input", "number", "integer", "boolean", "select", "password", "list", "object"]),
    );
    expect(all.some((field) => field.layout === "inline")).toBe(true);
    expect(all.some((field) => field.layout === "vertical")).toBe(true);
    expect(new Set(all.map((field) => field.span).filter(Boolean))).toEqual(new Set([4, 6, 8, 12]));
    expect(all.some((field) => field.hidden === true)).toBe(true);
    expect(all.some((field) => typeof field.label === "object" && field.label !== null)).toBe(true);
    expect(
      top.some(
        (field) =>
          field.type === "object" && field.fields?.some((child) => child.type === "password"),
      ),
    ).toBe(true);
    expect(
      top.some(
        (field) =>
          field.type === "object" && field.fields?.some((child) => child.type === "object"),
      ),
    ).toBe(true);
    const lists = top.filter((field) => field.type === "list");
    expect(lists.some((field) => (field.item?.fields?.length ?? 0) <= 3)).toBe(true);
    expect(
      lists.some(
        (field) =>
          (field.item?.fields?.length ?? 0) > 3 &&
          field.item?.fields?.some((child) => child.type === "password"),
      ),
    ).toBe(true);
  });
});
