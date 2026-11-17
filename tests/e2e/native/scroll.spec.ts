import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type { CaptureSelection, CaptureSource, ImageInput, ScrollCaptureState } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const helper = fileURLToPath(new URL("../../fixtures/scroll-target.ps1", import.meta.url));
const saveDialog = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
const execute = promisify(execFile);
const pluginId = "com.sol.test-scroll";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
type Session = { view: Page; invocationId: string; sessionId: string };
let sequence = 0;
function call<T>(session: Session, method: string, params: object = {}, business = false) {
  return invoke<Reply<T>>(session.view, "plugin_bridge", {
    request: {
      requestId: `scroll-${++sequence}`,
      ...(business ? { invocationId: session.invocationId } : {}),
      method,
      params,
    },
  });
}
async function ok<T>(session: Session, method: string, params: object = {}, business = false) {
  const reply = await call<T>(session, method, params, business);
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}
async function install(page: Page, native: NativeSession, grants: string[], id = pluginId) {
  const path = join(native.root, id);
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = id;
  manifest.permissions = ["screen:capture", "assets:export"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const prepared = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: prepared.token, permissions: grants });
}
async function open(page: Page, native: NativeSession, id = pluginId): Promise<Session> {
  const started = await invoke<{ invocationId: string; sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${id}:inspect`, query: "scroll" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((view) => view.url()))
    .toContainEqual(expect.stringContaining(`${id}/dist/index.html`));
  const view = pages().find((view) => view.url().includes(`${id}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(started.invocationId);
  return { view, ...started };
}
async function target(native: NativeSession) {
  const directory = join(native.root, "scroll-target");
  await mkdir(directory);
  const worker = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-STA", "-File", helper, directory],
    { windowsHide: true, stdio: "pipe" },
  );
  const exited = once(worker, "exit");
  let diagnostic = "";
  worker.stderr.on("data", (chunk: Buffer) => {
    diagnostic += chunk.toString();
  });
  const stop = async () => {
    await writeFile(join(directory, "stop"), "stop");
    await Promise.race([exited, new Promise<void>((resolve) => setTimeout(resolve, 3000))]);
    if (worker.exitCode === null && worker.signalCode === null) worker.kill();
    await exited;
  };
  try {
    await expect
      .poll(async () => {
        if (worker.exitCode !== null) throw new Error(diagnostic || "Scroll target exited");
        return readFile(join(directory, "ready"), "utf8").catch(() => null);
      })
      .toBe("ready");
  } catch (error) {
    await stop();
    throw error;
  }
  return {
    stop,
    send: async (action: string) => {
      await rm(join(directory, "ack"), { force: true });
      await writeFile(join(directory, "command"), action);
      await expect
        .poll(async () => {
          if (worker.exitCode !== null) throw new Error(diagnostic || "Scroll target exited");
          return readFile(join(directory, "ack"), "utf8").catch(() => null);
        })
        .toBe(action);
    },
  };
}
async function select(session: Session) {
  const sources = await ok<CaptureSource[]>(session, "screen.sources");
  const source = sources.find((item) => item.name === "Sol Scroll Pixel Target")!;
  expect(source).toBeTruthy();
  expect(source.bounds).toMatchObject({ width: 480, height: 320 });
  return ok<CaptureSelection>(
    session,
    "screen.createSelection",
    {
      selection: { sourceId: source.id, mode: "window", rect: source.bounds },
    },
    true,
  );
}
async function state(session: Session, taskId: string) {
  return ok<ScrollCaptureState>(session, "screen.scroll.get", { taskId });
}
async function verifyPixels(session: Session, image: ImageInput, contentHeight: number) {
  const resource = await ok<{ url: string; token: string }>(session, "assets.getUrl", {
    assetId: image.assetId,
  });
  try {
    const samples = await session.view.evaluate(async (url) => {
      const bitmap = await createImageBitmap(await (await fetch(url)).blob());
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const context = canvas.getContext("2d")!;
      context.drawImage(bitmap, 0, 0);
      const rows = Array.from({ length: bitmap.height }, (_, y) =>
        Array.from(context.getImageData(48, y, 1, 1).data),
      );
      bitmap.close();
      return { width: canvas.width, height: canvas.height, rows };
    }, resource.url);
    expect(samples.width).toBe(480);
    expect(samples.height).toBe(contentHeight + 48);
    for (let y = 0; y < contentHeight; y++)
      expect(samples.rows[y + 24], `原始内容行 ${y}`).toEqual([
        y % 251,
        (48 * 17 + y * 7) % 253,
        Math.floor(y / 251),
        255,
      ]);
    expect(samples.rows[0]).toEqual([9, 8, 7, 255]);
    expect(samples.rows.at(-1)).toEqual([9, 8, 7, 255]);
  } finally {
    await ok(session, "assets.releaseUrl", { token: resource.token });
  }
}

test("长图入口先检查授权，控制器回调不向插件或宿主页开放", async ({ page, native }) => {
  await install(page, native, []);
  const session = await open(page, native);
  const capabilities = await ok<{ feature: string; authorized: boolean }[]>(
    session,
    "host.getCapabilities",
    {
      features: ["screen:scroll-auto", "screen:scroll-manual"],
    },
  );
  expect(capabilities).toEqual([
    expect.objectContaining({ feature: "screen:scroll-auto", authorized: false }),
    expect.objectContaining({ feature: "screen:scroll-manual", authorized: false }),
  ]);
  for (const method of [
    "screen.scroll.start",
    "screen.scroll.get",
    "screen.scroll.finish",
    "screen.scroll.cancel",
  ])
    expect(await call(session, method, {}, true)).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
  for (const view of [page, session.view])
    await expect(
      invoke(view, "scroll_control", { request: { taskId: "fake", action: "cancel" } }),
    ).rejects.toBeTruthy();
});

test("长图拒绝伪造选区、非整数上限和旧调用，未知任务取消幂等", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const session = await open(page, native);
  const capabilities = await ok<{ feature: string; authorized: boolean }[]>(
    session,
    "host.getCapabilities",
    {
      features: ["screen:scroll-auto", "screen:scroll-manual", "record:mp4"],
    },
  );
  expect(capabilities).toEqual([
    expect.objectContaining({ feature: "screen:scroll-auto", authorized: true }),
    expect.objectContaining({ feature: "screen:scroll-manual", authorized: true }),
    expect.objectContaining({ feature: "record:mp4", authorized: false }),
  ]);
  const selection = {
    sourceId: "fake",
    targetId: "fake",
    mode: "window",
    rect: { x: 0, y: 0, width: 100, height: 100 },
  };
  for (const capture of [
    { selection, mode: "fake" },
    { selection, mode: "auto", maxHeight: 1.5 },
    { selection, mode: "auto", maxHeight: 0 },
    { selection, mode: "manual", extra: true },
  ])
    expect(await call(session, "screen.scroll.start", { capture }, true)).toMatchObject({
      ok: false,
      error: { code: "INVALID_ARGUMENT" },
    });
  expect(await call(session, "screen.scroll.get", { taskId: "fake" })).toMatchObject({
    ok: false,
    error: { code: "NOT_FOUND" },
  });
  await ok(session, "screen.scroll.cancel", { taskId: "fake" });
  await ok(session, "screen.scroll.cancel", { taskId: "fake" });
  await open(page, native);
  expect(
    await call(session, "screen.scroll.start", { capture: { selection, mode: "auto" } }, true),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
});

test("自动长图真实拼接且创建页关闭后继续，重复完成和导出保护有效", async ({ page, native }) => {
  await install(page, native, ["screen:capture", "assets:export"]);
  let session = await open(page, native);
  const probe = await target(native);
  try {
    const selection = await select(session);
    const started = await ok<ScrollCaptureState>(
      session,
      "screen.scroll.start",
      { capture: { selection, mode: "auto" } },
      true,
    );
    await expect(
      invoke(page, "plugins_enable", { pluginId, enabled: false }),
    ).rejects.toMatchObject({ code: "CONFLICT" });
    await expect(invoke(page, "app_quit")).rejects.toMatchObject({ code: "CONFLICT" });
    await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" });
    session = await open(page, native);
    await expect.poll(async () => (await state(session, started.taskId)).state).toBe("completed");
    const image = await ok<ImageInput>(session, "screen.scroll.finish", { taskId: started.taskId });
    expect(await ok(session, "screen.scroll.finish", { taskId: started.taskId })).toEqual(image);
    await verifyPixels(session, image, 1600);
    await install(page, native, ["screen:capture"], "com.sol.scroll-other");
    const other = await open(page, native, "com.sol.scroll-other");
    expect(await call(other, "screen.scroll.get", { taskId: started.taskId })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    await expect(
      invoke(page, "plugins_enable", { pluginId, enabled: false }),
    ).rejects.toMatchObject({ code: "CONFLICT" });
    const destination = join(native.root, "scroll.png");
    const saving = call(session, "assets.export", {
      assetId: image.assetId,
      options: { suggestedName: "scroll.png" },
    });
    await execute(
      "powershell.exe",
      ["-NoProfile", "-File", saveDialog, String(native.pid), destination],
      { windowsHide: true, timeout: 15_000 },
    );
    expect(await saving).toMatchObject({ ok: true, result: { saved: true } });
    expect((await readFile(destination)).subarray(0, 8).toString("hex")).toBe("89504e470d0a1a0a");
    await invoke(page, "plugins_enable", { pluginId, enabled: false });
    await expect
      .poll(
        () =>
          native.browser
            .contexts()[0]!
            .pages()
            .filter((view) => view.url().includes("/__scroll/")).length,
      )
      .toBe(0);
  } finally {
    await probe.stop();
  }
});

test("手动长图响应真实方向键、向上回看去重，取消保留已授予页面的结果", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const session = await open(page, native);
  const probe = await target(native);
  try {
    const selection = await select(session);
    const started = await ok<ScrollCaptureState>(
      session,
      "screen.scroll.start",
      { capture: { selection, mode: "manual" } },
      true,
    );
    await probe.send("down");
    await expect.poll(async () => (await state(session, started.taskId)).capturedFrames).toBe(2);
    for (const action of ["up", "down"]) {
      await probe.send(action);
      await session.view.waitForTimeout(400);
      expect((await state(session, started.taskId)).capturedFrames).toBe(2);
    }
    await probe.send("down");
    await expect.poll(async () => (await state(session, started.taskId)).capturedFrames).toBe(3);
    const image = await ok<ImageInput>(session, "screen.scroll.finish", { taskId: started.taskId });
    await verifyPixels(session, image, 464);
    await ok(session, "screen.scroll.cancel", { taskId: started.taskId });
    await ok(session, "screen.scroll.cancel", { taskId: started.taskId });
    await ok(session, "assets.info", { assetId: image.assetId });
    expect(await call(session, "screen.scroll.finish", { taskId: started.taskId })).toMatchObject({
      ok: false,
      error: { code: "CANCELLED" },
    });
  } finally {
    await probe.stop();
  }
});

test("长图上限保留此前像素，原生 Esc 取消并销毁控制器", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const session = await open(page, native);
  const probe = await target(native);
  try {
    const selection = await select(session);
    const limited = await ok<ScrollCaptureState>(
      session,
      "screen.scroll.start",
      { capture: { selection, mode: "manual", maxHeight: 320 } },
      true,
    );
    await probe.send("down");
    await expect.poll(async () => (await state(session, limited.taskId)).state).toBe("completed");
    expect(await state(session, limited.taskId)).toMatchObject({
      error: "QUOTA_EXCEEDED",
      height: 320,
    });
    const image = await ok<ImageInput>(session, "screen.scroll.finish", { taskId: limited.taskId });
    await verifyPixels(session, image, 272);
    await ok(session, "screen.scroll.cancel", { taskId: limited.taskId });
    const cancelled = await ok<ScrollCaptureState>(
      session,
      "screen.scroll.start",
      { capture: { selection, mode: "manual" } },
      true,
    );
    await probe.send("escape");
    await expect.poll(async () => (await state(session, cancelled.taskId)).state).toBe("cancelled");
    await expect
      .poll(
        () =>
          native.browser
            .contexts()[0]!
            .pages()
            .filter((view) => view.url().includes("/__scroll/")).length,
      )
      .toBe(0);
  } finally {
    await probe.stop();
  }
});
