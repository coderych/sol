import { createHash, randomUUID } from "node:crypto";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, writeFile, access } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type { AssetInfo, CaptureSelection, CaptureSource, RecordingSnapshot } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";
import { redGif } from "../support/recording-assets";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const owner = "com.sol.test-record";
const screenHelper = fileURLToPath(new URL("../../fixtures/screen-target.ps1", import.meta.url));
const confirmHelper = fileURLToPath(new URL("../../fixtures/confirm-dialog.ps1", import.meta.url));
const saveHelper = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
const menuHelper = fileURLToPath(new URL("../../fixtures/select-menu.ps1", import.meta.url));
const windowHelper = fileURLToPath(new URL("../../fixtures/record-window.ps1", import.meta.url));
const execute = promisify(execFile);
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;
function call<T>(page: Page, method: string, params: object = {}, invocationId?: string) {
  return invoke<Reply<T>>(page, "plugin_bridge", {
    request: {
      requestId: `record-${++sequence}`,
      method,
      params,
      ...(invocationId ? { invocationId } : {}),
    },
  });
}
async function ok<T>(page: Page, method: string, params: object = {}) {
  const result = await call<T>(page, method, params);
  expect(result, JSON.stringify(result.error)).toMatchObject({ ok: true });
  return result.result!;
}
async function close(view: Page) {
  try {
    await ok(view, "window.close");
  } catch (error) {
    if (!view.isClosed()) throw error;
  }
  await expect.poll(() => view.isClosed()).toBe(true);
}
async function install(
  page: Page,
  native: NativeSession,
  pluginId = owner,
  grants = ["screen:record", "assets:export"],
) {
  const path = join(native.root, `record-package-${pluginId}`);
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = ["screen:record", "assets:export"];
  const inspect = manifest.commands.find((command: { code: string }) => command.code === "inspect");
  inspect.presentation = "detached";
  delete inspect.detachable;
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const prepared = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: prepared.token, permissions: grants });
}
async function open(page: Page, native: NativeSession, pluginId = owner) {
  const started = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "record" },
  });
  await expect
    .poll(() =>
      native.browser
        .contexts()[0]!
        .pages()
        .map((view) => view.url()),
    )
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(started.invocationId);
  return { view, sessionId: started.sessionId, invocationId: started.invocationId };
}
async function seed(native: NativeSession, state: "completed" | "recording", limitReached = false) {
  const taskId = `record-task-${randomUUID()}`;
  const assetId = `asset-${randomUUID()}`;
  const snapshot: RecordingSnapshot = {
    taskId,
    state,
    elapsedMs: 100,
    byteSize: 0,
    format: "gif",
    systemAudio: { enabled: false, volume: 1 },
    microphone: { enabled: false, volume: 1 },
  };
  if (limitReached) snapshot.error = { code: "QUOTA_EXCEEDED", message: "容量停止，保留此前结果" };
  await mkdir(join(native.root, "assets"), { recursive: true });
  const database = new DatabaseSync(join(native.root, "sol.db"));
  try {
    database.exec("PRAGMA foreign_keys=ON");
    if (state === "completed") {
      const bytes = redGif();
      await writeFile(join(native.root, "assets", assetId), bytes);
      snapshot.resultAssetId = assetId;
      snapshot.byteSize = bytes.length;
      database
        .prepare("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?,?)")
        .run(
          assetId,
          owner,
          assetId,
          "image/gif",
          bytes.length,
          createHash("sha256").update(bytes).digest("hex"),
          Date.now(),
          32,
          24,
        );
    }
    database
      .prepare("INSERT INTO recording_task VALUES(?,?,?,?,?,?,?)")
      .run(
        taskId,
        owner,
        state,
        0,
        snapshot.resultAssetId ?? null,
        JSON.stringify(snapshot),
        Date.now(),
      );
  } finally {
    database.close();
  }
  return snapshot;
}

async function screenTarget(native: NativeSession) {
  const directory = join(native.root, `record-target-${randomUUID()}`);
  await mkdir(directory);
  const child = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-STA", "-File", screenHelper, directory],
    {
      windowsHide: true,
      stdio: "pipe",
    },
  );
  const exited = once(child, "exit");
  let diagnostic = "";
  child.stderr.on("data", (chunk: Buffer) => {
    diagnostic += chunk.toString();
  });
  const stop = async () => {
    if (child.exitCode !== null || child.signalCode !== null) return;
    await writeFile(join(directory, "screen-stop"), "stop");
    await Promise.race([exited, new Promise<void>((resolve) => setTimeout(resolve, 3000))]);
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await exited;
  };
  try {
    await expect
      .poll(async () => {
        if (child.exitCode !== null) throw new Error(diagnostic || "录制像素目标已退出");
        return readFile(join(directory, "screen-ready"), "utf8").catch(() => null);
      })
      .toBe("ready");
  } catch (error) {
    await stop();
    throw error;
  }
  return { stop };
}

async function recordingSelection(view: Page, invocationId: string) {
  const sources = await ok<CaptureSource[]>(view, "screen.sources");
  const source = sources.find(
    (source) => source.kind === "window" && source.name === "Sol Screen Pixel Target",
  );
  expect(source).toBeTruthy();
  const reply = await call<CaptureSelection>(
    view,
    "screen.createSelection",
    {
      selection: { sourceId: source!.id, mode: "window", rect: source!.bounds },
    },
    invocationId,
  );
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}

async function controller(native: NativeSession, taskId: string, format = "GIF") {
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find((page) => page.url().endsWith(`/__record/${taskId}`));
      return Boolean(view);
    })
    .toBe(true);
  await expect(view!.locator("#status")).toContainText(format);
  return view!;
}

async function confirm(native: NativeSession, buttonId: number) {
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      confirmHelper,
      "-ProcessId",
      String(native.pid),
      "-Title",
      "Sol",
      "-ButtonId",
      String(buttonId),
    ],
    { windowsHide: true, timeout: 15000 },
  );
}

async function saveDialog(native: NativeSession, path: string, buttonId = 1) {
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      saveHelper,
      String(native.pid),
      path,
      String(buttonId),
    ],
    { windowsHide: true, timeout: 15000 },
  );
}

async function videoPixels(view: Page, assetId: string, times: number[]) {
  const resource = await ok<{ url: string; token: string }>(view, "assets.getUrl", { assetId });
  try {
    return await view.evaluate(
      async ({ url, times }) => {
        const video = document.createElement("video");
        video.muted = true;
        video.preload = "auto";
        const wait = (event: string) =>
          new Promise<void>((resolve, reject) => {
            const timer = setTimeout(() => {
              cleanup();
              reject(new Error(`视频 ${event} 超时`));
            }, 10000);
            const ready = () => {
              cleanup();
              resolve();
            };
            const failed = () => {
              cleanup();
              reject(new Error(`视频解码失败 ${video.error?.code}`));
            };
            const cleanup = () => {
              clearTimeout(timer);
              video.removeEventListener(event, ready);
              video.removeEventListener("error", failed);
            };
            video.addEventListener(event, ready, { once: true });
            video.addEventListener("error", failed, { once: true });
          });
        try {
          const loaded = wait("loadeddata");
          video.src = url;
          await loaded;
          const canvas = document.createElement("canvas");
          canvas.width = video.videoWidth;
          canvas.height = video.videoHeight;
          const context = canvas.getContext("2d")!;
          const frames: number[][][] = [];
          for (const time of times) {
            const sought = wait("seeked");
            video.currentTime = time;
            await sought;
            context.drawImage(video, 0, 0);
            frames.push(
              [
                [160, 120],
                [480, 120],
                [160, 360],
                [480, 360],
                [40, 80],
              ].map(([x, y]) => Array.from(context.getImageData(x!, y!, 1, 1).data)),
            );
          }
          return {
            width: video.videoWidth,
            height: video.videoHeight,
            duration: video.duration,
            frames,
          };
        } finally {
          video.removeAttribute("src");
          video.load();
        }
      },
      { url: resource.url, times },
    );
  } finally {
    await ok(view, "assets.releaseUrl", { token: resource.token });
  }
}

test("录制授权、参数及控制器 IPC 边界在采集前拒绝", async ({ native }) => {
  const page = native.page;
  const denied = "com.sol.record-denied";
  await install(page, native, denied, []);
  let current = await open(page, native, denied);
  expect(await call(current.view, "screen.record.getCurrent")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await expect(
    invoke(current.view, "record_control", {
      request: { taskId: "record-task-fake", action: "stop" },
    }),
  ).rejects.toBeTruthy();
  await install(page, native);
  current = await open(page, native);
  const recording = {
    selection: {
      targetId: "fake",
      sourceId: "fake",
      mode: "region",
      rect: { x: 0, y: 0, width: 32, height: 24 },
    },
    format: "mp4",
    fps: 30,
    systemAudio: { enabled: false, volume: 1 },
    microphone: { enabled: false, volume: 1 },
    includeCursor: false,
  };
  expect(await ok(current.view, "screen.record.getCurrent")).toBeNull();
  for (const [changes, code] of [
    [{ fps: 0 }, "INVALID_ARGUMENT"],
    [{ format: "gif", fps: 51 }, "UNSUPPORTED_FEATURE"],
    [{ format: "gif", systemAudio: { enabled: true } }, "UNSUPPORTED_FEATURE"],
    [{ microphone: { enabled: true, volume: 2 } }, "INVALID_ARGUMENT"],
  ] as const) {
    expect(
      await call(
        current.view,
        "screen.record.start",
        { recording: { ...recording, ...changes } },
        current.invocationId,
      ),
    ).toMatchObject({ ok: false, error: { code } });
  }
  expect(await ok(current.view, "screen.record.getCurrent")).toBeNull();
});

test("封装结果重启恢复、隔离插件、失败导出保留槽位并独立持有资产", async ({ native }) => {
  let page = native.page;
  await install(page, native);
  const before = await seed(native, "completed");
  page = await native.restart();
  let { view } = await open(page, native);
  expect(await ok<RecordingSnapshot>(view, "screen.record.getCurrent")).toMatchObject({
    ...before,
  });
  const metadata = await ok<AssetInfo>(view, "assets.info", { assetId: before.resultAssetId });
  expect(metadata).toMatchObject({
    id: before.resultAssetId,
    mimeType: "image/gif",
    width: 32,
    height: 24,
    byteSize: before.byteSize,
  });
  const { url } = await ok<{ url: string; token: string }>(view, "assets.getUrl", {
    assetId: before.resultAssetId,
  });
  expect(
    await view.evaluate(async (url) => {
      const img = new Image();
      img.src = url;
      await img.decode();
      return [img.naturalWidth, img.naturalHeight];
    }, url),
  ).toEqual([32, 24]);
  expect(
    await call(view, "assets.export", {
      assetId: before.resultAssetId,
      options: { suggestedName: "record.mp4", format: "mp4" },
    }),
  ).toMatchObject({ ok: false, error: { code: "UNSUPPORTED_FORMAT" } });
  expect(await ok<RecordingSnapshot>(view, "screen.record.getCurrent")).toMatchObject({
    ...before,
  });
  await expect(
    invoke(page, "plugins_enable", { pluginId: owner, enabled: false }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  await close(view);
  ({ view } = await open(page, native));
  expect(await ok<RecordingSnapshot>(view, "screen.record.getCurrent")).toMatchObject({
    ...before,
  });
  const other = "com.sol.record-other";
  await install(page, native, other);
  const foreign = await open(page, native, other);
  expect(await ok(foreign.view, "screen.record.getCurrent")).toBeNull();
  for (const method of ["screen.record.get", "screen.record.cancel"])
    expect(await call(foreign.view, method, { taskId: before.taskId })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
  expect(await call(foreign.view, "assets.info", { assetId: before.resultAssetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await ok(view, "screen.record.cancel", { taskId: before.taskId });
  expect(await ok(view, "screen.record.getCurrent")).toBeNull();
  await expect(access(join(native.root, "assets", before.resultAssetId!))).resolves.toBeUndefined();
  expect(await ok<AssetInfo>(view, "assets.info", { assetId: before.resultAssetId })).toMatchObject(
    { ...metadata },
  );
  await close(view);
  await expect
    .poll(async () =>
      access(join(native.root, "assets", before.resultAssetId!)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
});

test("中断录制反馈失败并仅清理宿主临时文件", async ({ native }) => {
  let page = native.page;
  await install(page, native);
  const before = await seed(native, "recording");
  const temporary = join(native.root, "assets", `.record-${randomUUID()}.mp4`);
  const unrelated = join(native.root, "assets", ".record-user.mp4");
  await writeFile(temporary, "unsealed");
  await writeFile(unrelated, "preserve");
  page = await native.restart();
  const { view } = await open(page, native);
  const recovered = await ok<RecordingSnapshot>(view, "screen.record.getCurrent");
  expect(recovered).toMatchObject({
    taskId: before.taskId,
    state: "failed",
    error: { code: "IO_ERROR" },
  });
  expect(recovered.resultAssetId).toBeUndefined();
  await expect(access(temporary)).rejects.toBeTruthy();
  expect(await readFile(unrelated, "utf8")).toBe("preserve");
  await ok(view, "screen.record.cancel", { taskId: before.taskId });
  expect(await ok(view, "screen.record.getCurrent")).toBeNull();
});

test("容量停止的完整结果重启后仍可重复停止并读取", async ({ native }) => {
  let page = native.page;
  await install(page, native);
  const before = await seed(native, "completed", true);
  page = await native.restart();
  const { view } = await open(page, native);
  expect(await ok<RecordingSnapshot>(view, "screen.record.getCurrent")).toMatchObject({
    ...before,
  });
  const stopped = await ok<{ taskId: string; asset: AssetInfo }>(view, "screen.record.stop", {
    taskId: before.taskId,
  });
  expect(stopped).toMatchObject({
    taskId: before.taskId,
    asset: { id: before.resultAssetId, mimeType: "image/gif" },
  });
  expect(await ok(view, "screen.record.stop", { taskId: before.taskId })).toEqual(stopped);
  expect(await ok<RecordingSnapshot>(view, "screen.record.getCurrent")).toMatchObject({
    ...before,
  });
});

test("托盘重建已封装结果控制器并原生保存，不重新获取录屏授权", async ({ native }) => {
  let page = native.page;
  await install(page, native, owner, []);
  const before = await seed(native, "completed");
  page = await native.restart();
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      menuHelper,
      String(native.pid),
      "恢复录制 · 插件测试工具箱",
      "-Tray",
    ],
    { windowsHide: true, timeout: 15000 },
  );
  const controls = await controller(native, before.taskId);
  await expect(controls.locator("#status")).toContainText("待保存");
  await expect
    .poll(() =>
      controls.locator("#gif").evaluate((image) => (image as HTMLImageElement).naturalWidth),
    )
    .toBe(32);
  const { view } = await open(page, native);
  expect(await call(view, "screen.record.getCurrent")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const destination = join(native.root, "tray-restored.gif");
  await controls.locator("#save").click();
  await saveDialog(native, destination);
  await expect(controls.locator("#status")).toContainText("已保存");
  expect(await readFile(destination)).toEqual(redGif());
  await invoke(page, "plugins_enable", { pluginId: owner, enabled: false });
  await expect.poll(() => controls.isClosed()).toBe(true);
});

test("WGC MP4 真实像素、暂停续接、实时标注及页面隐藏后录制，封装后重启恢复", async ({ native }) => {
  test.setTimeout(60000);
  let page = native.page;
  await install(page, native);
  let { view, invocationId } = await open(page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  try {
    const selection = await recordingSelection(view, invocationId);
    const recording = {
      selection,
      format: "mp4",
      fps: 10,
      includeCursor: false,
      systemAudio: { enabled: false },
      microphone: { enabled: false },
    };
    const created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      { recording },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    expect(await call(view, "screen.record.start", { recording }, invocationId)).toMatchObject({
      ok: false,
      error: { code: "CONFLICT" },
    });
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(500);
    const paused = await ok<RecordingSnapshot>(view, "screen.record.pause", { taskId });
    expect(paused.state).toBe("paused");
    expect(await ok(view, "screen.record.pause", { taskId })).toMatchObject({
      state: "paused",
      elapsedMs: paused.elapsedMs,
    });
    await new Promise<void>((resolve) => setTimeout(resolve, 500));
    expect(await ok(view, "screen.record.get", { taskId })).toMatchObject({
      state: "paused",
      elapsedMs: paused.elapsedMs,
    });
    await ok(view, "screen.record.setAnnotations", {
      taskId,
      annotations: [
        {
          kind: "rectangle",
          rect: { x: 40, y: 40, width: 160, height: 120 },
          color: "#ff00ff",
          width: 12,
        },
      ],
    });
    expect(await ok(view, "screen.record.resume", { taskId })).toMatchObject({
      state: "recording",
    });
    await ok(view, "window.hide");
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(paused.elapsedMs + 500);
    ({ view, invocationId } = await open(page, native));
    expect(await ok(view, "screen.record.getCurrent")).toMatchObject({
      taskId,
      state: "recording",
    });
    const replies = await Promise.all([
      call<{ taskId: string; asset: AssetInfo }>(view, "screen.record.stop", { taskId }),
      call<{ taskId: string; asset: AssetInfo }>(view, "screen.record.stop", { taskId }),
    ]);
    for (const reply of replies)
      expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true, result: { taskId } });
    expect(replies[1].result).toEqual(replies[0].result);
    const result = replies[0].result!;
    const completed = await ok<RecordingSnapshot>(view, "screen.record.getCurrent");
    expect(completed).toMatchObject({ taskId, state: "completed", resultAssetId: result.asset.id });
    expect(completed.error).toBeUndefined();
    const pixels = await videoPixels(view, result.asset.id, [0.1, paused.elapsedMs / 1000 + 0.2]);
    expect([pixels.width, pixels.height]).toEqual([640, 480]);
    expect(Math.abs(pixels.duration * 1000 - completed.elapsedMs)).toBeLessThan(200);
    const near = (actual: number[], expected: number[]) =>
      expect(
        Math.max(...actual.map((value, index) => Math.abs(value - expected[index]!))),
      ).toBeLessThan(20);
    for (const frame of pixels.frames) {
      for (const [index, color] of [
        [240, 32, 16, 255],
        [16, 192, 64, 255],
        [32, 64, 224, 255],
        [240, 208, 32, 255],
      ].entries()) {
        near(frame[index]!, color);
      }
    }
    near(pixels.frames[0]![4]!, [240, 32, 16, 255]);
    near(pixels.frames[1]![4]!, [255, 0, 255, 255]);
    await close(view);
    page = await native.restart();
    ({ view } = await open(page, native));
    expect(await ok(view, "screen.record.getCurrent")).toMatchObject({ ...completed });
    expect(await ok(view, "screen.record.stop", { taskId })).toEqual(result);
    expect(await videoPixels(view, result.asset.id, [0.1])).toMatchObject({
      width: 640,
      height: 480,
    });
  } finally {
    if (taskId && !view.isClosed()) await call(view, "screen.record.cancel", { taskId });
    await target.stop();
  }
});

test("WGC 桌面区域录制排除实际覆盖目标的 Sol 控制器，保留底层像素", async ({ native }) => {
  await install(native.page, native);
  const { view, invocationId } = await open(native.page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  try {
    const sources = await ok<CaptureSource[]>(view, "screen.sources");
    const window = sources.find((source) => source.name === "Sol Screen Pixel Target")!;
    expect(window).toBeTruthy();
    const display = sources.find(
      (source) =>
        source.kind === "display" &&
        source.bounds.x <= window.bounds.x &&
        source.bounds.y <= window.bounds.y &&
        source.bounds.x + source.bounds.width >= window.bounds.x + window.bounds.width &&
        source.bounds.y + source.bounds.height >= window.bounds.y + window.bounds.height,
    );
    expect(display).toBeTruthy();
    const selected = await call<CaptureSelection>(
      view,
      "screen.createSelection",
      { selection: { sourceId: display!.id, mode: "region", rect: window.bounds } },
      invocationId,
    );
    expect(selected, JSON.stringify(selected.error)).toMatchObject({ ok: true });
    const created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      {
        recording: {
          selection: selected.result,
          format: "mp4",
          fps: 10,
          includeCursor: false,
          systemAudio: { enabled: false },
          microphone: { enabled: false },
        },
      },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    const controls = await controller(native, taskId, "MP4");
    await controls.evaluate(() => {
      document.body.style.background = "#ff00ff";
    });
    const probe = await execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        windowHelper,
        String(native.pid),
        "Sol · 录制",
        String(window.bounds.x),
        String(window.bounds.y),
        "-Move",
      ],
      { windowsHide: true, timeout: 15000 },
    );
    expect(JSON.parse(probe.stdout)).toMatchObject({
      affinity: 0x11,
      visible: true,
      unobscured: true,
    });
    const covered = await ok<RecordingSnapshot>(view, "screen.record.get", { taskId });
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThan(covered.elapsedMs + 600);
    const result = await ok<{ asset: AssetInfo }>(view, "screen.record.stop", { taskId });
    const pixels = await videoPixels(view, result.asset.id, [(covered.elapsedMs + 300) / 1000]);
    expect([pixels.width, pixels.height]).toEqual([640, 480]);
    for (const [index, color] of [
      [240, 32, 16, 255],
      [16, 192, 64, 255],
      [32, 64, 224, 255],
      [240, 208, 32, 255],
    ].entries()) {
      expect(
        Math.max(
          ...pixels.frames[0]![index]!.map((value, channel) => Math.abs(value - color[channel]!)),
        ),
      ).toBeLessThan(20);
    }
  } finally {
    if (taskId && !view.isClosed()) await call(view, "screen.record.cancel", { taskId });
    await target.stop();
  }
});

test("WGC GIF 取消释放结果槽位，真实目标关闭后录制失败且不发布资产", async ({ native }) => {
  const page = native.page;
  await install(page, native);
  const { view, invocationId } = await open(page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  try {
    const selection = await recordingSelection(view, invocationId);
    const recording = {
      selection,
      format: "gif",
      fps: 10,
      includeCursor: false,
      systemAudio: { enabled: false },
      microphone: { enabled: false },
    };
    let created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      { recording },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(200);
    await ok(view, "screen.record.cancel", { taskId });
    expect(await ok(view, "screen.record.getCurrent")).toBeNull();
    created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      { recording },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(200);
    await target.stop();
    await expect
      .poll(async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).state)
      .toBe("failed");
    const failed = await ok<RecordingSnapshot>(view, "screen.record.get", { taskId });
    expect(failed.error).toMatchObject({ code: "TARGET_UNAVAILABLE" });
    expect(failed.resultAssetId).toBeUndefined();
  } finally {
    if (taskId) await call(view, "screen.record.cancel", { taskId });
    await target.stop();
  }
});

test("WGC 控制器取消完成后关闭窗口，立即重新启动录制不冲突", async ({ page, native }) => {
  await install(page, native);
  const { view, invocationId } = await open(page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  try {
    const selection = await recordingSelection(view, invocationId);
    const recording = {
      selection,
      format: "gif",
      fps: 10,
      includeCursor: false,
      systemAudio: { enabled: false },
      microphone: { enabled: false },
    };
    const created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      { recording },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(200);
    const controls = await controller(native, taskId);
    await controls.getByRole("button", { name: "取消录制", exact: true }).click();
    await expect.poll(() => controls.isClosed()).toBe(true);
    expect(await ok(view, "screen.record.getCurrent")).toBeNull();
    const restarted = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      { recording },
      invocationId,
    );
    expect(restarted, JSON.stringify(restarted.error)).toMatchObject({ ok: true });
    taskId = restarted.result!.taskId;
    expect(taskId).not.toBe(created.result!.taskId);
  } finally {
    if (taskId && !view.isClosed()) await call(view, "screen.record.cancel", { taskId });
    await target.stop();
  }
});

test("WGC 原生关闭三选项保留任务，保存取消不释放结果，重新保存后解除管理保护", async ({
  page,
  native,
}) => {
  test.setTimeout(60000);
  await install(page, native);
  let { view, invocationId, sessionId } = await open(page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  try {
    const selection = await recordingSelection(view, invocationId);
    const created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      {
        recording: {
          selection,
          format: "gif",
          fps: 10,
          includeCursor: false,
          systemAudio: { enabled: false },
          microphone: { enabled: false },
        },
      },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    const controls = await controller(native, taskId);
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThanOrEqual(300);
    const before = await ok<RecordingSnapshot>(view, "screen.record.get", { taskId });
    const cancelledClosing = call(view, "window.close");
    await confirm(native, 1001);
    expect(await cancelledClosing).toMatchObject({ ok: true });
    expect(view.isClosed()).toBe(false);
    expect(
      await invoke(page, "plugin:window|is_visible", { label: `plugin-window-${sessionId}` }),
    ).toBe(true);
    const continuedClosing = call(view, "window.close");
    await confirm(native, 1008);
    expect(await continuedClosing).toMatchObject({ ok: true });
    await expect
      .poll(() => invoke(page, "plugin:window|is_visible", { label: `plugin-window-${sessionId}` }))
      .toBe(false);
    await expect
      .poll(
        async () => (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs,
      )
      .toBeGreaterThan(before.elapsedMs + 300);
    ({ view, invocationId, sessionId } = await open(page, native));
    const packagePath = join(native.root, `record-package-${owner}`);
    const manifestPath = join(packagePath, "sol.plugin.json");
    const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
    manifest.version = "0.2.0";
    await writeFile(manifestPath, JSON.stringify(manifest));
    const update = await invoke<{ token: string }>(page, "plugins_prepare", { path: packagePath });
    for (const [name, operation] of [
      [
        "update",
        () =>
          invoke(page, "plugins_install", {
            token: update.token,
            permissions: ["screen:record", "assets:export"],
          }),
      ],
      ["disable", () => invoke(page, "plugins_enable", { pluginId: owner, enabled: false })],
      ["uninstall", () => invoke(page, "plugins_uninstall", { pluginId: owner, removeData: true })],
      ["quit", () => invoke(page, "app_quit")],
    ] as const) {
      const current = await ok<RecordingSnapshot>(view, "screen.record.get", { taskId });
      await test.info().attach(`recording-before-${name}`, {
        body: JSON.stringify(current),
        contentType: "application/json",
      });
      expect(current, JSON.stringify(current)).toMatchObject({ state: "recording" });
      await expect(operation(), name).rejects.toMatchObject({ code: "CONFLICT" });
    }
    expect(
      (await invoke<{ id: string; version: string }[]>(page, "plugins_list")).find(
        (plugin) => plugin.id === owner,
      )?.version,
    ).toBe("0.1.0");
    await controls.locator("#close").click();
    await confirm(native, 1004);
    await expect
      .poll(() => ok<RecordingSnapshot>(view, "screen.record.get", { taskId }))
      .toMatchObject({ state: "completed" });
    await saveDialog(native, join(native.root, "cancelled.gif"), 2);
    await expect(controls.locator("#status")).toContainText("待保存");
    const completed = await ok<RecordingSnapshot>(view, "screen.record.getCurrent");
    expect(completed).toMatchObject({
      taskId,
      state: "completed",
      resultAssetId: expect.any(String),
    });
    expect(completed.error).toBeUndefined();
    expect(
      await invoke(page, "plugin:window|is_visible", { label: `record-control-${taskId}` }),
    ).toBe(true);
    await expect(controls.locator("#gif")).toBeVisible();
    await expect
      .poll(() =>
        controls.locator("#gif").evaluate((image) => (image as HTMLImageElement).naturalWidth),
      )
      .toBe(640);
    await expect(
      invoke(page, "plugins_enable", { pluginId: owner, enabled: false }),
    ).rejects.toMatchObject({ code: "CONFLICT" });
    const destination = join(native.root, "native-close.gif");
    const bytes = await readFile(join(native.root, "assets", completed.resultAssetId!));
    await controls.locator("#save").click();
    await saveDialog(native, destination);
    await expect(controls.locator("#status")).toContainText("已保存");
    expect(await readFile(destination)).toEqual(bytes);
    expect(await ok(view, "screen.record.getCurrent")).toBeNull();
    await invoke(page, "plugins_enable", { pluginId: owner, enabled: false });
    await expect.poll(() => controls.isClosed()).toBe(true);
  } finally {
    if (taskId && !view.isClosed())
      await Promise.race([
        call(view, "screen.record.cancel", { taskId }).catch(() => undefined),
        new Promise<void>((resolve) => setTimeout(resolve, 5000)),
      ]);
    await target.stop();
  }
});

test("WGC 双音源 MP4 的实际 AAC、独立开关和音量，暂停续接保持音画时钟", async ({
  page,
  native,
}) => {
  test.setTimeout(90000);
  await install(page, native);
  const { view, invocationId } = await open(page, native);
  const target = await screenTarget(native);
  let taskId: string | undefined;
  await view.locator("pre").click();
  const tone = await view.evaluate(async () => {
    const context = new AudioContext({ sampleRate: 48000 });
    await context.resume();
    const oscillator = context.createOscillator();
    const gain = context.createGain();
    oscillator.frequency.value = 440;
    gain.gain.value = 0.05;
    oscillator.connect(gain).connect(context.destination);
    oscillator.start();
    (globalThis as any).recordTestTone = { context, oscillator };
    return context.state;
  });
  expect(tone).toBe("running");
  try {
    const selection = await recordingSelection(view, invocationId);
    const created = await call<RecordingSnapshot>(
      view,
      "screen.record.start",
      {
        recording: {
          selection,
          format: "mp4",
          fps: 10,
          includeCursor: false,
          systemAudio: { enabled: true, volume: 1 },
          microphone: { enabled: true, volume: 1 },
        },
      },
      invocationId,
    );
    expect(created, JSON.stringify(created.error)).toMatchObject({ ok: true });
    taskId = created.result!.taskId;
    const elapsed = async () =>
      (await ok<RecordingSnapshot>(view, "screen.record.get", { taskId })).elapsedMs;
    const segment = async () => {
      const start = await elapsed();
      await expect.poll(elapsed).toBeGreaterThanOrEqual(start + 700);
      return [(start + 200) / 1000, (start + 600) / 1000];
    };
    await segment();
    expect(
      await ok(view, "screen.record.setAudio", {
        taskId,
        tracks: {
          systemAudio: { enabled: true, volume: 1 },
          microphone: { enabled: false, volume: 1 },
        },
      }),
    ).toMatchObject({ systemAudio: { enabled: true }, microphone: { enabled: false } });
    const full = await segment();
    const paused = await ok<RecordingSnapshot>(view, "screen.record.pause", { taskId });
    await new Promise<void>((resolve) => setTimeout(resolve, 500));
    expect(await elapsed()).toBe(paused.elapsedMs);
    await ok(view, "screen.record.resume", { taskId });
    await ok(view, "screen.record.setAudio", {
      taskId,
      tracks: {
        systemAudio: { enabled: true, volume: 0.25 },
        microphone: { enabled: false, volume: 1 },
      },
    });
    const quiet = await segment();
    await ok(view, "screen.record.setAudio", {
      taskId,
      tracks: {
        systemAudio: { enabled: false, volume: 1 },
        microphone: { enabled: true, volume: 1 },
      },
    });
    await segment();
    await ok(view, "screen.record.setAudio", {
      taskId,
      tracks: {
        systemAudio: { enabled: false, volume: 1 },
        microphone: { enabled: false, volume: 1 },
      },
    });
    const silent = await segment();
    const result = await ok<{ asset: AssetInfo }>(view, "screen.record.stop", { taskId });
    const completed = await ok<RecordingSnapshot>(view, "screen.record.getCurrent");
    expect(completed.error).toBeUndefined();
    const bytes = await readFile(join(native.root, "assets", result.asset.id));
    const audio = await view.evaluate(
      async ({ bytes, segments }) => {
        const context = new AudioContext();
        try {
          const input = Uint8Array.from(atob(bytes), (value) => value.charCodeAt(0));
          const buffer = await context.decodeAudioData(input.buffer);
          const samples = buffer.getChannelData(0);
          return {
            duration: buffer.duration,
            channels: buffer.numberOfChannels,
            levels: segments.map(([start, end]) => {
              const first = Math.floor(start! * buffer.sampleRate);
              const last = Math.min(samples.length, Math.floor(end! * buffer.sampleRate));
              let energy = 0,
                real = 0,
                imaginary = 0;
              for (let index = first; index < last; index++) {
                const value = samples[index]!;
                const phase = (2 * Math.PI * 440 * index) / buffer.sampleRate;
                energy += value * value;
                real += value * Math.cos(phase);
                imaginary += value * Math.sin(phase);
              }
              return {
                rms: Math.sqrt(energy / (last - first)),
                tone: (2 * Math.hypot(real, imaginary)) / (last - first),
              };
            }),
          };
        } finally {
          await context.close();
        }
      },
      { bytes: bytes.toString("base64"), segments: [full, quiet, silent] },
    );
    const video = await videoPixels(view, result.asset.id, [0.1, completed.elapsedMs / 1000 - 0.2]);
    expect(audio.channels).toBe(2);
    expect(Math.abs(audio.duration - video.duration)).toBeLessThan(0.15);
    expect(Math.abs(audio.duration * 1000 - completed.elapsedMs)).toBeLessThan(150);
    expect(audio.levels[0]!.tone).toBeGreaterThan(0.001);
    expect(audio.levels[1]!.tone / audio.levels[0]!.tone).toBeGreaterThan(0.18);
    expect(audio.levels[1]!.tone / audio.levels[0]!.tone).toBeLessThan(0.32);
    expect(audio.levels[2]!.rms).toBeLessThan(0.0001);
    await test.info().attach("decoded-audio-levels", {
      body: JSON.stringify({
        ...audio,
        videoDuration: video.duration,
        elapsedMs: completed.elapsedMs,
      }),
      contentType: "application/json",
    });
  } finally {
    await view
      .evaluate(async () => {
        const tone = (globalThis as any).recordTestTone;
        tone?.oscillator.stop();
        await tone?.context.close();
        delete (globalThis as any).recordTestTone;
      })
      .catch(() => undefined);
    if (taskId && !view.isClosed()) await call(view, "screen.record.cancel", { taskId });
    await target.stop();
  }
});
