import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-image-pin";
const nativeWindow = fileURLToPath(new URL("../../fixtures/image-pin-window.ps1", import.meta.url));
const execute = promisify(execFile);
type Rectangle = { Left: number; Top: number; Right: number; Bottom: number };
async function windowState(native: NativeSession, action = "inspect", handle = 0) {
  const result = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      nativeWindow,
      String(native.pid),
      action,
      String(handle),
    ],
    { windowsHide: true },
  );
  return JSON.parse(result.stdout) as Array<{
    Handle: number;
    Visible: boolean;
    Topmost: boolean;
    Resizable: boolean;
    LeftInset: number;
    TopInset: number;
    Bounds: Rectangle;
    Work: Rectangle;
  }>;
}
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;
function call<T>(view: Page, method: string, params: object = {}) {
  return invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `pin-${++sequence}`, method, params },
  });
}
async function ok<T>(view: Page, method: string, params: object = {}) {
  const reply = await call<T>(view, method, params);
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}
async function install(page: Page, native: NativeSession, grants = ["screen:capture"]) {
  const path = join(native.root, "pin-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.name = "Sol Image Pin Target";
  manifest.permissions = ["screen:capture", "screen:record"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge=globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type,payload})=>{if(type!=="invoke")return;
      const invocationId=payload.context.invocationId;
      const reply=bridge.invoke({requestId:"pin",invocationId,method:"window.pinImage",params:{assetId:"fake"}});
      bridge.send({type:"complete",invocationId,result:{data:reply}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: grants });
}
async function open(page: Page, native: NativeSession) {
  const session = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "pin image" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((view) => view.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  return {
    ...session,
    view: pages().find((view) => view.url().includes(`${pluginId}/dist/index.html`))!,
  };
}
function pins(native: NativeSession) {
  return native.browser
    .contexts()[0]!
    .pages()
    .filter((view) => view.url().includes(`${pluginId}/__pin/`));
}
async function image(view: Page) {
  return view.evaluate(async (requestId) => {
    const canvas = document.createElement("canvas");
    canvas.width = 80;
    canvas.height = 64;
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#ff0000";
    context.fillRect(0, 0, 40, 64);
    context.fillStyle = "#00ff00";
    context.fillRect(40, 0, 40, 64);
    const blob = await new Promise<Blob>((resolve) =>
      canvas.toBlob((blob) => resolve(blob!), "image/png"),
    );
    const transport = (
      globalThis as typeof globalThis & {
        __SOL_TRANSPORT__: {
          invokeBinary(request: unknown, bytes: Uint8Array): Promise<Reply<{ assetId: string }>>;
        };
      }
    ).__SOL_TRANSPORT__;
    const reply = await transport.invokeBinary(
      { requestId, method: "assets.createImage", params: { mimeType: "image/png" } },
      new Uint8Array(await blob.arrayBuffer()),
    );
    if (!reply.ok) throw reply.error;
    return { assetId: reply.result!.assetId };
  }, `image-${++sequence}`);
}
async function samples(view: Page) {
  return view.evaluate(async () => {
    const image = document.querySelector<HTMLImageElement>("#image")!;
    const bitmap = await createImageBitmap(await (await fetch(image.src)).blob());
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(bitmap, 0, 0);
    return {
      width: image.naturalWidth,
      height: image.naturalHeight,
      left: Array.from(context.getImageData(10, 10, 1, 1).data),
      right: Array.from(context.getImageData(60, 10, 1, 1).data),
    };
  });
}
const expectedPixels = { width: 80, height: 64, left: [255, 0, 0, 255], right: [0, 255, 0, 255] };
async function assetExists(native: NativeSession, id: string) {
  return readFile(join(native.root, "assets", id)).then(
    () => true,
    () => false,
  );
}

test("置顶图片多实例保留原始像素，创建页面退出后持有资产，最后关闭时回收", async ({
  page,
  native,
}) => {
  await install(page, native);
  const { view, sessionId } = await open(page, native);
  const source = await image(view);
  const first = await ok<{ sessionId: string }>(view, "window.pinImage", source);
  const second = await ok<{ sessionId: string }>(view, "window.pinImage", source);
  expect(first.sessionId).not.toBe(second.sessionId);
  expect(pins(native)).toHaveLength(2);
  const one = pins(native).find((view) => view.url().endsWith(first.sessionId))!;
  const two = pins(native).find((view) => view.url().endsWith(second.sessionId))!;
  for (const id of [first.sessionId, second.sessionId]) {
    const shell = native.browser
      .contexts()[0]!
      .pages()
      .find((view) => view.url().includes(`sessionId=${id}`))!;
    await expect(shell.locator("header")).toHaveCount(1);
    await expect(shell.locator("header")).toContainText("Sol Image Pin Target");
    await expect(shell.getByRole("button", { name: "取消置顶", exact: true })).toBeVisible();
    await expect(shell.getByRole("button", { name: "关闭", exact: true })).toBeVisible();
  }
  const windows = await windowState(native);
  expect(windows).toHaveLength(2);
  for (const window of windows) {
    expect(window, JSON.stringify(windows)).toMatchObject({
      Visible: true,
      Topmost: true,
      Resizable: true,
    });
    expect(window.TopInset, "无框客户区不为系统标题栏留出额外高度").toBeLessThanOrEqual(
      window.LeftInset + 2,
    );
    expect(window.Bounds.Left).toBeGreaterThanOrEqual(window.Work.Left);
    expect(window.Bounds.Top).toBeGreaterThanOrEqual(window.Work.Top);
    expect(window.Bounds.Right).toBeLessThanOrEqual(window.Work.Right);
    expect(window.Bounds.Bottom).toBeLessThanOrEqual(window.Work.Bottom);
  }
  const before = await Promise.all([one, two].map((view) => view.locator("img").boundingBox()));
  await windowState(native, "resize", windows[0]!.Handle);
  await expect
    .poll(async () => {
      const current = await Promise.all(
        [one, two].map((view) => view.locator("img").boundingBox()),
      );
      return current.some(
        (rect, index) => rect!.width > before[index]!.width && rect!.height > before[index]!.height,
      );
    })
    .toBe(true);
  for (const pin of [one, two]) {
    expect(await samples(pin)).toEqual(expectedPixels);
    const url = await pin.locator("img").getAttribute("src");
    expect(await view.evaluate(async (url) => (await fetch(url!)).status, url)).toBe(403);
    expect(await view.evaluate(async (url) => (await fetch(url)).status, pin.url())).toBe(403);
    await expect(
      invoke(pin, "plugin_bridge", {
        request: { requestId: "forged", method: "assets.read", params: source },
      }),
    ).rejects.toBeTruthy();
  }
  await ok(view, "assets.release", source);
  await invoke(page, "plugin_control", { sessionId, action: "close" });
  await expect.poll(() => view.isClosed()).toBe(true);
  for (const pin of [one, two]) expect(await samples(pin)).toEqual(expectedPixels);
  await windowState(native, "close", windows[0]!.Handle);
  await expect.poll(() => pins(native).length).toBe(1);
  const remaining = pins(native)[0]!;
  expect(await assetExists(native, source.assetId)).toBe(true);
  expect(await samples(remaining)).toEqual(expectedPixels);
  await remaining.locator("body").press("Escape");
  await expect.poll(() => pins(native).length).toBe(0);
  await expect.poll(() => assetExists(native, source.assetId)).toBe(false);
});

test("置顶图片拒绝缺少截图授权、script 与越权宿主回调", async ({ page, native }) => {
  await install(page, native, ["screen:record"]);
  const { view } = await open(page, native);
  expect(await call(view, "window.pinImage", { assetId: "fake" })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await expect(invoke(view, "image_pin", { action: "close" })).rejects.toBeTruthy();
  await expect(invoke(page, "image_pin", { action: "close" })).rejects.toBeTruthy();
  const result = await invoke<{ data: Reply<unknown> }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input`, query: "pin" },
  });
  expect(result.data).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  expect(pins(native)).toHaveLength(0);
});

test("置顶创建失败或取消不留下窗口，禁用插件关闭全部置顶并释放资产", async ({ page, native }) => {
  await install(page, native);
  const { view } = await open(page, native);
  expect(
    await invoke<{ data: Reply<unknown> }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:copy-input`, query: "pin" },
    }),
  ).toMatchObject({ data: { ok: false, error: { code: "INVALID_CONTEXT" } } });
  expect(await call(view, "window.pinImage", { assetId: "fake" })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const damaged = await image(view);
  const path = join(native.root, "assets", damaged.assetId);
  const original = await readFile(path);
  await writeFile(path, "damaged image");
  expect(await call(view, "window.pinImage", damaged)).toMatchObject({
    ok: false,
    error: { code: "IO_ERROR" },
  });
  await expect.poll(() => pins(native).length).toBe(0);
  await writeFile(path, original);
  const cancelled = await view.evaluate(
    async ({ requestId, assetId }) => {
      const request = window.__TAURI_INTERNALS__.invoke<Reply<unknown>>("plugin_bridge", {
        request: { requestId, method: "window.pinImage", params: { assetId } },
      });
      await window.__TAURI_INTERNALS__.invoke("plugin_bridge", {
        request: {
          requestId: `${requestId}-cancel`,
          method: "bridge.cancel",
          params: { requestId },
        },
      });
      return request;
    },
    { requestId: `cancel-pin-${++sequence}`, assetId: damaged.assetId },
  );
  expect(cancelled).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
  await expect.poll(() => pins(native).length).toBe(0);
  await ok(view, "assets.release", damaged);
  await expect.poll(() => assetExists(native, damaged.assetId)).toBe(false);
  const source = await image(view);
  const pinned = await ok<{ sessionId: string }>(view, "window.pinImage", source);
  await ok(view, "window.pinImage", source);
  await ok(view, "assets.release", source);
  expect(pins(native)).toHaveLength(2);
  const shell = native.browser
    .contexts()[0]!
    .pages()
    .find((view) => view.url().includes(`sessionId=${pinned.sessionId}`))!;
  await shell.getByRole("button", { name: "关闭", exact: true }).click();
  await expect.poll(() => pins(native).length).toBe(1);
  expect(await assetExists(native, source.assetId)).toBe(true);
  await invoke(page, "plugins_enable", { pluginId, enabled: false });
  await expect.poll(() => pins(native).length).toBe(0);
  await expect.poll(() => assetExists(native, source.assetId)).toBe(false);
  expect(
    (await readdir(join(native.root, "assets"))).filter((name) => name.startsWith(".upload")),
  ).toEqual([]);
});
