// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { runInThisContext } from "node:vm";
import type { RecordingSnapshot } from "@sol/core";
import html from "../../../src-tauri/src/plugins/record/control.html?raw";
import script from "../../../src-tauri/src/plugins/record/control.js?raw";

const globals = globalThis as unknown as Record<string, unknown>;
let snapshot: RecordingSnapshot;
let invoke: ReturnType<typeof vi.fn>;
const listeners: EventListenerOrEventListenerObject[] = [];
function update(next: RecordingSnapshot) {
  (globals.__SOL_RECORD_UPDATE__ as (snapshot: RecordingSnapshot) => void)(next);
}
function element<T extends HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}
function mount(format: "gif" | "mp4" = "mp4", audioError?: { code: string; message: string }) {
  snapshot.format = format;
  globals.__SOL_RECORD__ = {
    taskId: snapshot.taskId,
    snapshot,
    english: false,
    pageUrl: "http://sol-plugin.localhost/org.sol.test/__record/record-task-test",
    theme: { tokens: { "--background": "#fff" }, snapshot: { appearance: "light" } },
    devices: [{ id: "speaker", name: "<img src=broken>", kind: "system" }],
    audioError,
  };
  document.body.innerHTML = html.match(/<body>([\s\S]*?)<\/body>/)![1];
  Object.defineProperty(document, "readyState", { configurable: true, value: "complete" });
  runInThisContext(script, { filename: "record-control.js" });
}
beforeEach(() => {
  const addListener = document.addEventListener.bind(document);
  vi.spyOn(document, "addEventListener").mockImplementation((type, listener, options) => {
    if (type === "keydown" && listener) listeners.push(listener);
    addListener(type, listener, options);
  });
  snapshot = {
    taskId: "record-task-test",
    state: "recording",
    elapsedMs: 10_000,
    byteSize: 1024,
    format: "mp4",
    systemAudio: { enabled: false, volume: 1 },
    microphone: { enabled: true, volume: 0.5 },
  };
  invoke = vi.fn(async () => snapshot);
  globals.__TAURI_INTERNALS__ = { invoke };
});
afterEach(() => {
  for (const listener of listeners) document.removeEventListener("keydown", listener);
  listeners.length = 0;
  vi.restoreAllMocks();
  for (const key of [
    "__SOL_RECORD__",
    "__SOL_RECORD_UPDATE__",
    "__SOL_RECORD_ERROR__",
    "__SOL_APPLY_THEME__",
    "__TAURI_INTERNALS__",
  ])
    delete globals[key];
  delete (document as unknown as Record<string, unknown>).readyState;
  document.body.innerHTML = "";
});

describe("宿主录制控制器", () => {
  it("音源不可用时说明原因并保留暂停、停止和结果保存", async () => {
    snapshot.microphone.enabled = false;
    mount("mp4", { code: "UNSUPPORTED_FEATURE", message: "音频设备暂不可用" });
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    expect(element("audio-error").hidden).toBe(false);
    expect(element("audio-error").textContent).toBe("音频设备暂不可用");
    expect(element<HTMLFieldSetElement>("audio").disabled).toBe(true);
    expect(element<HTMLButtonElement>("pause").disabled).toBe(false);
    element("pause").click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke).toHaveBeenLastCalledWith("record_control", {
      request: { taskId: snapshot.taskId, action: "pause" },
    });
    update({ ...snapshot, state: "completed", resultAssetId: "asset-video" });
    expect(element<HTMLButtonElement>("save").disabled).toBe(false);
    expect(element("audio-error").hidden).toBe(false);
    expect(element<HTMLFieldSetElement>("audio").disabled).toBe(true);
  });
  it("展示原生状态、独立音源与受控预览，文本不解析为 HTML", async () => {
    mount();
    expect(element<HTMLInputElement>("system-enabled").checked).toBe(false);
    expect(element<HTMLInputElement>("microphone-volume").value).toBe("0.5");
    expect(element("system-device").textContent).toContain("<img src=broken>");
    expect(element("system-device").querySelector("img")).toBeNull();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("record_control", {
        request: { taskId: snapshot.taskId, action: "ready" },
      }),
    );
    update({ ...snapshot, state: "paused" });
    expect(element("pause").textContent).toBe("继续录制");
    expect(element<HTMLButtonElement>("stop").disabled).toBe(false);
    update({ ...snapshot, state: "completed", resultAssetId: "asset-video" });
    expect(element("preview").hidden).toBe(false);
    expect(element<HTMLVideoElement>("video").src).toBe(
      "http://sol-plugin.localhost/org.sol.test/__record/record-task-test/result",
    );
    expect(element<HTMLButtonElement>("save").hidden).toBe(false);
    expect(element<HTMLFieldSetElement>("audio").disabled).toBe(true);
    expect(element("cancel").textContent).toBe("放弃结果");
  });
  it("音源变更失败恢复已确认配置并显示错误", async () => {
    mount();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    invoke.mockRejectedValueOnce({ code: "TARGET_UNAVAILABLE", message: "音源已断开" });
    element<HTMLInputElement>("system-enabled").checked = true;
    element("system-enabled").dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(element("error").textContent).toBe("音源已断开"));
    expect(element<HTMLInputElement>("system-enabled").checked).toBe(false);
    expect(element<HTMLInputElement>("microphone-enabled").checked).toBe(true);
    expect(element<HTMLInputElement>("microphone-volume").value).toBe("0.5");
  });
  it("容量停止反馈原因并保留 GIF 预览与保存入口", async () => {
    snapshot.microphone.enabled = false;
    mount("gif");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    const completed: RecordingSnapshot = {
      ...snapshot,
      state: "completed",
      resultAssetId: "asset-gif",
      error: { code: "QUOTA_EXCEEDED", message: "容量停止，保留此前结果" },
    };
    update(completed);
    expect(element("error").textContent).toBe(completed.error!.message);
    expect(element("gif").hidden).toBe(false);
    expect(element<HTMLButtonElement>("save").disabled).toBe(false);
    invoke.mockResolvedValueOnce({ snapshot: completed, saved: true });
    element("save").click();
    await vi.waitFor(() => expect(element("status").textContent).toContain("已保存"));
    expect(invoke).toHaveBeenLastCalledWith("record_control", {
      request: { taskId: snapshot.taskId, action: "save" },
    });
  });
  it("GIF 禁用音频，Esc 交给原生关闭保护", async () => {
    snapshot.microphone.enabled = false;
    mount("gif");
    expect(element<HTMLFieldSetElement>("audio").disabled).toBe(true);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("record_control", {
        request: { taskId: snapshot.taskId, action: "close" },
      }),
    );
    expect(invoke.mock.calls.some(([, args]) => args.request.action === "cancel")).toBe(false);
  });
});
