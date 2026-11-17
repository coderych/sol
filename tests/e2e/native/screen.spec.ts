import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { CaptureSelection, CaptureSource, ImageInput } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const helper = fileURLToPath(new URL("../../fixtures/screen-target.ps1", import.meta.url));
const pluginId = "com.sol.test-screen";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;
function call<T>(view: Page, invocationId: string, method: string, params: object = {}) {
  return invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `screen-${++sequence}`, invocationId, method, params },
  });
}
async function ok<T>(view: Page, invocationId: string, method: string, params: object = {}) {
  const reply = await call<T>(view, invocationId, method, params);
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}
async function install(page: Page, native: NativeSession, grants: string[]) {
  const path = join(native.root, "screen-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = ["screen:capture", "screen:record"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge=globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type,payload})=>{if(type!=="invoke")return;
      const invocationId=payload.context.invocationId;
      const selected=bridge.invoke({requestId:"select",invocationId,method:"screen.select",params:{mode:"display"}});
      const created=bridge.invoke({requestId:"create",invocationId,method:"screen.createSelection",params:{selection:{sourceId:"fake",mode:"region",rect:{x:0,y:0,width:10,height:10}}}});
      bridge.send({type:"complete",invocationId,result:{data:{selected,created}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
  );
  const prepared = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: prepared.token, permissions: grants });
}
async function open(page: Page, native: NativeSession) {
  const started = await invoke<{ invocationId: string; sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "screen" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((view) => view.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(started.invocationId);
  return { view, invocationId: started.invocationId, sessionId: started.sessionId };
}
async function target(native: NativeSession) {
  const directory = join(native.root, "screen-target");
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
    await writeFile(join(directory, "screen-stop"), "stop");
    await Promise.race([exited, new Promise<void>((resolve) => setTimeout(resolve, 3000))]);
    if (worker.exitCode === null && worker.signalCode === null) worker.kill();
    await exited;
  };
  try {
    await expect
      .poll(async () => {
        if (worker.exitCode !== null) throw new Error(diagnostic || "Screen target exited");
        return readFile(join(directory, "screen-ready"), "utf8").catch(() => null);
      })
      .toBe("ready");
  } catch (error) {
    await stop();
    throw error;
  }
  return {
    stop,
    move: async () => {
      await writeFile(join(directory, "screen-command"), "move");
      await expect
        .poll(() => readFile(join(directory, "screen-ack"), "utf8").catch(() => null))
        .toBe("move");
    },
  };
}
async function pixelSamples(view: Page, invocationId: string, image: ImageInput) {
  const resource = await ok<{ url: string; token: string }>(view, invocationId, "assets.getUrl", {
    assetId: image.assetId,
  });
  try {
    return await view.evaluate(async (url) => {
      const bitmap = await createImageBitmap(await (await fetch(url)).blob());
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const context = canvas.getContext("2d")!;
      context.drawImage(bitmap, 0, 0);
      const pixels = [
        [0.25, 0.25],
        [0.75, 0.25],
        [0.25, 0.75],
        [0.75, 0.75],
      ].map(([x, y]) =>
        Array.from(
          context.getImageData(Math.floor(bitmap.width * x!), Math.floor(bitmap.height * y!), 1, 1)
            .data,
        ),
      );
      bitmap.close();
      return { width: canvas.width, height: canvas.height, pixels };
    }, resource.url);
  } finally {
    await ok(view, invocationId, "assets.releaseUrl", { token: resource.token });
  }
}

test("屏幕 API 在读取系统来源之前拒绝未授权调用", async ({ page, native }) => {
  await install(page, native, []);
  const { view, invocationId } = await open(page, native);
  for (const method of [
    "screen.sources",
    "screen.select",
    "screen.createSelection",
    "screen.capture",
  ]) {
    expect(await call(view, invocationId, method)).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
  }
});

test("获准屏幕调用拒绝旧 invocation、伪造句柄和非整数矩形", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const { view, invocationId } = await open(page, native);
  expect(await call(view, invocationId, "screen.select", { mode: "fake" })).toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
  await expect(invoke(view, "screen_picker", { action: "cancel" })).rejects.toBeTruthy();
  await expect(invoke(page, "screen_picker", { action: "cancel" })).rejects.toBeTruthy();
  const rect = { x: -100, y: -100, width: 50, height: 50 };
  expect(
    await call(view, invocationId, "screen.createSelection", {
      selection: { sourceId: "fake", mode: "region", rect },
    }),
  ).toMatchObject({ ok: false, error: { code: "TARGET_UNAVAILABLE" } });
  for (const selection of [
    { sourceId: "fake", targetId: "fake", mode: "region", rect },
    { sourceId: "fake", mode: "region", rect: { ...rect, width: -1 } },
    { sourceId: "fake", mode: "region", rect: { ...rect, x: 0.5 } },
  ]) {
    expect(await call(view, invocationId, "screen.createSelection", { selection })).toMatchObject({
      ok: false,
      error: { code: "INVALID_ARGUMENT" },
    });
  }
  expect(
    await call(view, invocationId, "screen.capture", {
      capture: { selection: { sourceId: "fake", targetId: "fake", mode: "region", rect } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  await open(page, native);
  expect(await call(view, invocationId, "screen.sources")).toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
});

test("宿主覆盖层按显示器签发键盘选区，Esc 取消且旧调用及时销毁覆盖层", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  let { view, invocationId } = await open(page, native);
  const sources = await ok<CaptureSource[]>(view, invocationId, "screen.sources");
  const displays = sources.filter((source) => source.kind === "display");
  const pages = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((view) => view.url().includes("capture.html"));
  const waiting = call<CaptureSelection>(view, invocationId, "screen.select", { mode: "region" });
  await expect.poll(() => pages().length).toBe(displays.length);
  let picker = pages()[0]!;
  await expect(picker.locator("main")).toBeVisible();
  const display = await picker.evaluate(
    () =>
      (globalThis as unknown as { __SOL_CAPTURE_PICKER__: { display: CaptureSource } })
        .__SOL_CAPTURE_PICKER__.display,
  );
  await picker.locator("main").press("ArrowRight");
  await picker.locator("main").press("Enter");
  const selected = await waiting;
  expect(selected).toMatchObject({
    ok: true,
    result: {
      sourceId: display.id,
      mode: "region",
      rect: {
        x: display.bounds.x + Math.floor(display.bounds.width / 4) + 1,
        y: display.bounds.y + Math.floor(display.bounds.height / 4),
        width: Math.floor(display.bounds.width / 2),
        height: Math.floor(display.bounds.height / 2),
      },
    },
  });
  await expect.poll(() => pages().length).toBe(0);
  const cancelled = call(view, invocationId, "screen.select", { mode: "display" });
  await expect.poll(() => pages().length).toBe(displays.length);
  picker = pages()[0]!;
  await picker.locator("main").press("Escape");
  expect(await cancelled).toMatchObject({ ok: true, result: null });
  await expect.poll(() => pages().length).toBe(0);
  const replaced = call(view, invocationId, "screen.select", { mode: "display" });
  await expect.poll(() => pages().length).toBe(displays.length);
  ({ view, invocationId } = await open(page, native));
  expect(await replaced).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  await expect.poll(() => pages().length).toBe(0);
});

test("录制授权可查询来源和签发选区，捕获仍要求独立截图授权", async ({ page, native }) => {
  await install(page, native, ["screen:record"]);
  const { view, invocationId } = await open(page, native);
  expect(
    await call(view, invocationId, "screen.createSelection", {
      selection: {
        sourceId: "fake",
        mode: "display",
        rect: { x: 0, y: 0, width: 100, height: 100 },
      },
    }),
  ).toMatchObject({ ok: false, error: { code: "TARGET_UNAVAILABLE" } });
  expect(await call(view, invocationId, "screen.capture")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const reply = await call<CaptureSource[]>(view, invocationId, "screen.sources");
  if (reply.ok) {
    expect(reply.result!.some((source) => source.kind === "display")).toBe(true);
  } else {
    expect(reply.error).toMatchObject({ code: "OS_PERMISSION_DENIED" });
    test.info().annotations.push({
      type: "desktop-permission",
      description: "本次仅验证桌面不可捕获时的拒绝反馈，未验证屏幕像素",
    });
  }
});

test("获准 script 仍不能打开宿主选区或自行签发捕获句柄", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const result = await invoke<{ data: { selected: Reply<unknown>; created: Reply<unknown> } }>(
    page,
    "plugins_run",
    { request: { commandId: `${pluginId}:copy-input`, query: "screen" } },
  );
  for (const reply of [result.data.selected, result.data.created]) {
    expect(reply).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  }
});

test("WGC 捕获真实窗口及物理区域，移动后句柄失效且资产跨会话隔离", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const { view, invocationId, sessionId } = await open(page, native);
  const probe = await target(native);
  try {
    const sources = await ok<CaptureSource[]>(view, invocationId, "screen.sources");
    const source = sources.find(
      (source) => source.kind === "window" && source.name === "Sol Screen Pixel Target",
    )!;
    expect(source).toBeTruthy();
    expect(source.bounds).toMatchObject({ width: 640, height: 480 });
    expect(source.scaleFactor).toBeGreaterThanOrEqual(1);
    const refreshed = await ok<CaptureSource[]>(view, invocationId, "screen.sources");
    expect(refreshed.find((item) => item.id === source.id)).toBeTruthy();
    const selection = await ok<CaptureSelection>(view, invocationId, "screen.createSelection", {
      selection: { sourceId: source.id, mode: "window", rect: source.bounds },
    });
    const image = await ok<ImageInput>(view, invocationId, "screen.capture", {
      capture: { selection, includeCursor: false },
    });
    expect(await pixelSamples(view, invocationId, image)).toEqual({
      width: 640,
      height: 480,
      pixels: [
        [240, 32, 16, 255],
        [16, 192, 64, 255],
        [32, 64, 224, 255],
        [240, 208, 32, 255],
      ],
    });
    const region = { x: source.bounds.x + 40, y: source.bounds.y + 40, width: 80, height: 60 };
    const cropped = await ok<CaptureSelection>(view, invocationId, "screen.createSelection", {
      selection: { sourceId: source.id, mode: "region", rect: region },
    });
    const small = await ok<ImageInput>(view, invocationId, "screen.capture", {
      capture: { selection: cropped, includeCursor: false },
    });
    expect((await pixelSamples(view, invocationId, small)).pixels).toEqual(
      Array(4).fill([240, 32, 16, 255]),
    );
    const before = (await readdir(join(native.root, "assets"))).sort();
    const cancelled = await view.evaluate(
      async ({ invocationId, selection }) => {
        const invoke = window.__TAURI_INTERNALS__.invoke;
        const pending = invoke("plugin_bridge", {
          request: {
            requestId: "screen-cancelled",
            invocationId,
            method: "screen.capture",
            params: { capture: { selection, includeCursor: false } },
          },
        });
        await invoke("plugin_bridge", {
          request: {
            requestId: "screen-cancel",
            invocationId,
            method: "bridge.cancel",
            params: { requestId: "screen-cancelled" },
          },
        });
        return pending;
      },
      { invocationId, selection },
    );
    expect(cancelled).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
    expect((await readdir(join(native.root, "assets"))).sort()).toEqual(before);
    for (const malformed of [
      { sourceId: source.id, mode: "display", rect: source.bounds },
      {
        sourceId: source.id,
        mode: "region",
        rect: { ...source.bounds, width: source.bounds.width + 1 },
      },
    ]) {
      expect(
        await call(view, invocationId, "screen.createSelection", { selection: malformed }),
      ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
    }
    await probe.move();
    expect(
      await call(view, invocationId, "screen.capture", { capture: { selection } }),
    ).toMatchObject({ ok: false, error: { code: "TARGET_UNAVAILABLE" } });
    await invoke(page, "plugin_control", { sessionId, action: "close" });
    const reopened = await open(page, native);
    expect(
      await call(reopened.view, reopened.invocationId, "screen.capture", {
        capture: { selection },
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
    expect(
      await call(reopened.view, reopened.invocationId, "assets.info", { assetId: image.assetId }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  } finally {
    await probe.stop();
  }
});
