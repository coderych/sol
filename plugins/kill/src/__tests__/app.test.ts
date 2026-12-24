// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App as VueApp } from "vue";
import type { ProcessEntry } from "@sol/sdk";
import KillApp from "../App.vue";

interface BridgeRequest {
  requestId: string;
  invocationId?: string;
  method: string;
  params: Record<string, any>;
}

const sampleProcesses: ProcessEntry[] = [
  {
    pid: 43210,
    startedAt: "macos-proc:1700000000:123456",
    name: "node",
    executableName: "node",
    memoryBytes: 64 * 1024 * 1024,
    ports: [{ port: 3000, protocol: "tcp", address: "127.0.0.1" }],
    portsAvailable: true,
    terminationAllowed: true,
  },
  {
    pid: 1,
    startedAt: "macos-proc:1700000000:1",
    name: "launchd",
    executableName: "launchd",
    memoryBytes: 12 * 1024 * 1024,
    ports: [],
    portsAvailable: true,
    terminationAllowed: false,
  },
];

let vueApp: VueApp | undefined;
let root: HTMLDivElement | undefined;
let subscribers = new Set<(event: { type: string; payload: unknown }) => void>();
const invoke = vi.fn();

function emitHostEvent(type: string, payload: unknown): void {
  for (const listener of subscribers) listener({ type, payload });
}

async function mountApp(): Promise<HTMLDivElement> {
  root = document.createElement("div");
  document.body.append(root);
  vueApp = createApp(KillApp);
  vueApp.mount(root);
  await vi.waitFor(() =>
    expect(invoke.mock.calls.some(([req]) => req.method === "process.list")).toBe(true),
  );
  await nextTick();
  return root;
}

beforeEach(() => {
  subscribers = new Set();
  invoke.mockReset().mockImplementation((request: BridgeRequest) => {
    if (request.method === "commands.ready") {
      queueMicrotask(() =>
        emitHostEvent("enter", {
          invocationId: "inv-1",
          commandId: "com.sol.kill:processes",
          query: "",
        }),
      );
      return { requestId: request.requestId, ok: true, result: null };
    }
    if (request.method === "settings.get") {
      return {
        requestId: request.requestId,
        ok: true,
        result: { revision: 1, values: { autoRefreshSeconds: 0 } },
      };
    }
    if (request.method === "process.list") {
      return { requestId: request.requestId, ok: true, result: sampleProcesses };
    }
    if (request.method === "icons.resolve") {
      return {
        requestId: request.requestId,
        ok: false,
        error: { code: "NOT_FOUND", message: "no icon" },
      };
    }
    if (request.method === "ui.confirm") {
      return { requestId: request.requestId, ok: true, result: true };
    }
    if (request.method === "process.terminate") {
      return { requestId: request.requestId, ok: true, result: { terminated: true } };
    }
    return { requestId: request.requestId, ok: true, result: null };
  });
  vi.stubGlobal("__SOL_TRANSPORT__", {
    kind: "ui",
    invoke,
    subscribe(callback: (event: { type: string; payload: unknown }) => void) {
      subscribers.add(callback);
      return () => subscribers.delete(callback);
    },
  });
});

afterEach(() => {
  vueApp?.unmount();
  vueApp = undefined;
  root?.remove();
  root = undefined;
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("KillApp", () => {
  it("clicks PID to copy it without triggering termination", async () => {
    const container = await mountApp();
    const pidButton = container.querySelector<HTMLButtonElement>(
      'button[aria-label="复制 PID 43210"]',
    );
    expect(pidButton).not.toBeNull();

    pidButton!.click();

    await vi.waitFor(() =>
      expect(invoke.mock.calls.some(([req]) => req.method === "clipboard.writeText")).toBe(true),
    );
    const writeCall = invoke.mock.calls.find(([req]) => req.method === "clipboard.writeText")![0];
    expect(writeCall.params).toEqual({ text: "43210" });
    expect(writeCall.invocationId).toBe("inv-1");

    const toastCalls = invoke.mock.calls
      .map(([req]) => req)
      .filter((req) => req.method === "ui.toast");
    expect(toastCalls).toContainEqual(
      expect.objectContaining({
        params: { options: { message: "已复制 PID 43210", tone: "success" } },
      }),
    );
    expect(invoke.mock.calls.some(([req]) => req.method === "ui.confirm")).toBe(false);
    expect(invoke.mock.calls.some(([req]) => req.method === "process.terminate")).toBe(false);
    expect(pidButton!.title).toBe("已复制 PID");
  });

  it("confirms and terminates a process when clicking the kill button", async () => {
    const container = await mountApp();
    const killButton = container.querySelector<HTMLButtonElement>('button[aria-label="结束 node"]');
    expect(killButton).not.toBeNull();

    killButton!.click();

    await vi.waitFor(() =>
      expect(invoke.mock.calls.some(([req]) => req.method === "process.terminate")).toBe(true),
    );
    const confirmCall = invoke.mock.calls.find(([req]) => req.method === "ui.confirm")![0];
    expect(confirmCall.params.options).toMatchObject({
      title: "结束进程",
      tone: "destructive",
      confirmLabel: "结束进程",
    });
    const terminateCall = invoke.mock.calls.find(([req]) => req.method === "process.terminate")![0];
    expect(terminateCall.invocationId).toBe("inv-1");
    expect(terminateCall.params).toEqual({
      process: { pid: 43210, startedAt: "macos-proc:1700000000:123456" },
      mode: "graceful",
    });
  });

  it("confirms and force-terminates directly via the force-kill button or Shift+Enter", async () => {
    const container = await mountApp();
    const forceButton = container.querySelector<HTMLButtonElement>(
      'button[aria-label="强制结束 node"]',
    );
    expect(forceButton).not.toBeNull();

    forceButton!.click();

    await vi.waitFor(() =>
      expect(invoke.mock.calls.some(([req]) => req.method === "process.terminate")).toBe(true),
    );
    const confirmCall = invoke.mock.calls.find(([req]) => req.method === "ui.confirm")![0];
    expect(confirmCall.params.options).toMatchObject({
      title: "强制结束进程",
      tone: "destructive",
      confirmLabel: "强制结束",
    });
    const terminateCall = invoke.mock.calls.find(([req]) => req.method === "process.terminate")![0];
    expect(terminateCall.params).toEqual({
      process: { pid: 43210, startedAt: "macos-proc:1700000000:123456" },
      mode: "force",
    });

    invoke.mockClear();
    emitHostEvent("header-key", {
      key: "Enter",
      code: "Enter",
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      shiftKey: true,
      repeat: false,
      isComposing: false,
      defaultPrevented: false,
      keyCode: 13,
      value: "",
      selectionStart: 0,
      selectionEnd: 0,
    });
    await vi.waitFor(() =>
      expect(invoke.mock.calls.some(([req]) => req.method === "process.terminate")).toBe(true),
    );
    const shiftTerminateCall = invoke.mock.calls.find(
      ([req]) => req.method === "process.terminate",
    )![0];
    expect(shiftTerminateCall.params.mode).toBe("force");
  });

  it("shows force-kill button only when graceful termination fails, and hides it after force failure", async () => {
    await mountApp();
    invoke.mockImplementation((request: BridgeRequest) => {
      if (request.method === "ui.confirm") {
        return { requestId: request.requestId, ok: true, result: true };
      }
      if (request.method === "process.terminate") {
        return {
          requestId: request.requestId,
          ok: true,
          result: {
            terminated: false,
            reason:
              request.params.mode === "force"
                ? "操作系统拒绝结束目标进程"
                : "进程未在三秒内响应正常关闭，可点击「强制结束」立即终止",
            manualCommand: "kill -9 43210",
            shell: "posix",
          },
        };
      }
      return { requestId: request.requestId, ok: true, result: null };
    });

    const killButton = document.querySelector<HTMLButtonElement>('button[aria-label="结束 node"]')!;
    killButton.click();

    await vi.waitFor(() =>
      expect(document.body.textContent).toContain("无法正常结束：node（PID 43210）"),
    );
    expect(document.body.textContent).toContain("kill -9 43210");
    const dialogForceButton = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
      (btn) => btn.textContent?.trim() === "强制结束",
    );
    expect(dialogForceButton).toBeDefined();

    dialogForceButton!.click();

    await vi.waitFor(() =>
      expect(document.body.textContent).toContain("强制结束仍失败：node（PID 43210）"),
    );
    const remainingForceButton = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
      (btn) => btn.textContent?.trim() === "强制结束",
    );
    expect(remainingForceButton).toBeUndefined();
  });

  it("notifies the user instead of failing silently when ui.confirm errors", async () => {
    const container = await mountApp();
    invoke.mockImplementation((request: BridgeRequest) => {
      if (request.method === "ui.confirm") {
        return {
          requestId: request.requestId,
          ok: false,
          error: { code: "TIMEOUT", message: "确认弹窗初始化超时" },
        };
      }
      return { requestId: request.requestId, ok: true, result: null };
    });

    const killButton = container.querySelector<HTMLButtonElement>('button[aria-label="结束 node"]');
    killButton!.click();

    await vi.waitFor(() =>
      expect(
        invoke.mock.calls.some(
          ([req]) =>
            req.method === "ui.toast" &&
            String(req.params?.options?.message ?? "").includes("确认弹窗初始化超时"),
        ),
      ).toBe(true),
    );
    expect(invoke.mock.calls.some(([req]) => req.method === "process.terminate")).toBe(false);
  });
});
