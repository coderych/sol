import { mkdir, readFile, writeFile, copyFile } from "node:fs/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { test, expect, invoke } from "../support/native-host";
import { pluginManifest } from "../support/plugin-manifest";

const icon = fileURLToPath(
  new URL("../../../apps/desktop/src-tauri/icons/32x32.png", import.meta.url),
);
const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const execute = promisify(execFile);
const saveDialog = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
type Reply = { ok: boolean; result?: unknown; error?: { code: string } };
let sequence = 0;
function call(view: Page, method: string, params: object = {}, invocationId?: string) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId: `asset-${++sequence}`, method, params, invocationId },
  });
}
async function binary(
  view: Page,
  method: string,
  params: object,
  bytes: number[] = [],
): Promise<Reply> {
  return view.evaluate(
    async ({ request, bytes }) => {
      const transport = (
        globalThis as typeof globalThis & {
          __SOL_TRANSPORT__: { invokeBinary(request: unknown, bytes: Uint8Array): Promise<Reply> };
        }
      ).__SOL_TRANSPORT__;
      const result = await transport.invokeBinary(request, new Uint8Array(bytes));
      return result.ok && result.result instanceof Uint8Array
        ? { ...result, result: Array.from(result.result) }
        : result;
    },
    { request: { requestId: `binary-${++sequence}`, method, params }, bytes },
  );
}

test("真实 UI 资产字节往返、URL 独立回收与跨页面访问隔离", async ({ page, native }) => {
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.sdk-demo:demo", query: "sdk" },
  });
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((page) => page.url().includes("com.sol.sdk-demo/dist/index.html"))!;
  const bytes = await readFile(icon);
  const uploaded = await binary(
    view,
    "assets.createImage",
    { mimeType: "image/png" },
    Array.from(bytes),
  );
  expect(uploaded.ok).toBe(true);
  const image = uploaded.result as { assetId: string; width: number; height: number };
  expect(image).toMatchObject({ width: 32, height: 32 });
  expect(await binary(view, "assets.read", { assetId: image.assetId })).toMatchObject({
    ok: true,
    result: Array.from(bytes),
  });
  expect(
    await binary(view, "assets.createImage", { mimeType: "image/jpeg" }, Array.from(bytes)),
  ).toMatchObject({ ok: false, error: { code: "UNSUPPORTED_FORMAT" } });
  const first = (await call(view, "assets.getUrl", { assetId: image.assetId })).result as {
    url: string;
    token: string;
  };
  expect(
    await view.evaluate(
      async (url) => Array.from(new Uint8Array(await (await fetch(url)).arrayBuffer())),
      first.url,
    ),
  ).toEqual(Array.from(bytes));
  for (const [range, start, end] of [
    ["bytes=0-15", 0, 16],
    ["bytes=16-", 16, bytes.length],
    ["bytes=-16", bytes.length - 16, bytes.length],
  ] as const) {
    const response = await view.evaluate(
      async ({ url, range }) => {
        const response = await fetch(url, { headers: { Range: range } });
        return {
          status: response.status,
          range: response.headers.get("Content-Range"),
          size: response.headers.get("Content-Length"),
          bytes: Array.from(new Uint8Array(await response.arrayBuffer())),
        };
      },
      { url: first.url, range },
    );
    expect(response).toEqual({
      status: 206,
      range: `bytes ${start}-${end - 1}/${bytes.length}`,
      size: String(end - start),
      bytes: Array.from(bytes.subarray(start, end)),
    });
  }
  const invalid = await view.evaluate(
    async ({ url, size }) => {
      const response = await fetch(url, { headers: { Range: `bytes=${size}-` } });
      return {
        status: response.status,
        range: response.headers.get("Content-Range"),
        size: (await response.arrayBuffer()).byteLength,
      };
    },
    { url: first.url, size: bytes.length },
  );
  expect(invalid).toEqual({ status: 416, range: `bytes */${bytes.length}`, size: 0 });
  expect(
    await view.evaluate(async (url) => {
      const response = await fetch(url, { method: "HEAD" });
      return {
        status: response.status,
        size: response.headers.get("Content-Length"),
        bytes: (await response.arrayBuffer()).byteLength,
      };
    }, first.url),
  ).toEqual({ status: 200, size: String(bytes.length), bytes: 0 });
  expect(await call(view, "assets.releaseUrl", { token: first.token })).toMatchObject({ ok: true });
  expect(await call(view, "assets.info", { assetId: image.assetId })).toMatchObject({
    ok: true,
    result: { mimeType: "image/png", byteSize: bytes.length },
  });
  expect(await view.evaluate(async (url) => (await fetch(url)).status, first.url)).toBe(403);
  const second = (await call(view, "assets.getUrl", { assetId: image.assetId })).result as {
    url: string;
    token: string;
  };
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: fixture });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.test-toolbox:inspect", query: "asset isolation" },
  });
  const other = native.browser
    .contexts()[0]!
    .pages()
    .find((page) => page.url().includes("com.sol.test-toolbox/dist/"))!;
  expect(await binary(other, "assets.read", { assetId: image.assetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  expect(
    await other.evaluate(
      async (url) => (await fetch(url, { headers: { Range: "bytes=0-15" } })).status,
      second.url,
    ),
  ).toBe(403);
  expect(await call(view, "assets.release", { assetId: image.assetId })).toMatchObject({
    ok: true,
  });
  expect(await view.evaluate(async (url) => (await fetch(url)).status, second.url)).toBe(200);
  await call(view, "assets.releaseUrl", { token: second.token });
  expect(await call(view, "assets.info", { assetId: image.assetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await expect
    .poll(() =>
      readFile(join(native.root, "assets", image.assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
});

test("图像编辑的原生预览、取色与转码导出使用相同像素", async ({ page, native }) => {
  const { invocationId } = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.sdk-demo:demo", query: "sdk" },
  });
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((page) => page.url().includes("com.sol.sdk-demo/dist/index.html"))!;
  const source = await view.evaluate(async () => {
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
    return Array.from(new Uint8Array(await blob.arrayBuffer()));
  });
  const created = await binary(view, "assets.createImage", { mimeType: "image/png" }, source);
  expect(created.ok).toBe(true);
  const original = created.result as { assetId: string };
  const edit = await call(view, "assets.editImage", {
    assetId: original.assetId,
    edit: {
      crop: { x: 10, y: 8, width: 60, height: 40 },
      annotations: [
        { kind: "line", from: { x: 10, y: 20 }, to: { x: 50, y: 20 }, color: "#0000ff", width: 4 },
      ],
      redactions: [{ rect: { x: 0, y: 0, width: 4, height: 4 }, mode: "solid" }],
    },
  });
  expect(edit).toMatchObject({
    ok: true,
    result: { width: 60, height: 40, mimeType: "image/png" },
  });
  const edited = edit.result as { assetId: string };
  expect(edited.assetId).not.toBe(original.assetId);
  const url = (await call(view, "assets.getUrl", { assetId: edited.assetId })).result as {
    url: string;
  };
  const pixels = await view.evaluate(async (url) => {
    const image = await createImageBitmap(await (await fetch(url)).blob());
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    image.close();
    return [
      [0, 0],
      [8, 8],
      [48, 8],
      [20, 20],
    ].map(([x, y]) => Array.from(context.getImageData(x!, y!, 1, 1).data));
  }, url.url);
  expect(pixels).toEqual([
    [0, 0, 0, 255],
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
  ]);
  expect(
    await call(
      view,
      "screen.pickColor",
      { assetId: edited.assetId, point: { x: 20, y: 20 } },
      invocationId,
    ),
  ).toMatchObject({ ok: true, result: { r: 0, g: 0, b: 255, a: 1, hex: "#0000ff" } });
  expect(
    await call(
      view,
      "screen.pickColor",
      { assetId: edited.assetId, point: { x: 60, y: 20 } },
      invocationId,
    ),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(
    await call(view, "assets.editImage", {
      assetId: edited.assetId,
      edit: { crop: { x: 0, y: 0, width: 61, height: 40 } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(await binary(view, "assets.read", { assetId: original.assetId })).toMatchObject({
    ok: true,
    result: source,
  });
  for (const format of ["webp", "jpeg"] as const) {
    const destination = join(native.root, `edited.${format}`);
    const pending = call(view, "assets.export", {
      assetId: edited.assetId,
      options: { suggestedName: `edited.${format}`, format },
    });
    await execute(
      "powershell.exe",
      ["-NoProfile", "-File", saveDialog, String(native.pid), destination],
      { windowsHide: true, timeout: 15_000 },
    );
    expect(await pending).toMatchObject({
      ok: true,
      result: { saved: true, displayPath: destination },
    });
    const bytes = Array.from(await readFile(destination));
    const decoded = await binary(
      view,
      "assets.createImage",
      { mimeType: `image/${format}` },
      bytes,
    );
    expect(decoded).toMatchObject({ ok: true, result: { width: 60, height: 40 } });
    const exported = decoded.result as { assetId: string };
    const sampled = await call(
      view,
      "screen.pickColor",
      { assetId: exported.assetId, point: { x: 48, y: 8 } },
      invocationId,
    );
    expect(sampled).toMatchObject({ ok: true });
    const color = sampled.result as { r: number; g: number; b: number };
    expect(color.g).toBeGreaterThan(245);
    expect(color.r).toBeLessThan(10);
    expect(color.b).toBeLessThan(10);
  }
});

test("QuickJS 通过长度帧往返二进制，进程结束后清理资产", async ({ page, native }) => {
  const root = join(native.root, "asset-script");
  await mkdir(join(root, "dist"), { recursive: true });
  await mkdir(join(root, "public"));
  await copyFile(icon, join(root, "public/icon.png"));
  const bytes = Array.from(await readFile(icon));
  await writeFile(
    join(root, "sol.plugin.json"),
    JSON.stringify(
      pluginManifest({
        id: "com.example.asset-script",
        name: "资产脚本",
        commands: [
          {
            code: "roundtrip",
            name: "资产往返",
            type: "script",
            runtime: "dist/actions.js",
            handler: "roundtrip",
          },
        ],
      }),
    ),
  );
  await writeFile(
    join(root, "dist/actions.js"),
    `
const transport = globalThis.__SOL_TRANSPORT__;
transport.subscribe((event) => {
  if (event.type !== 'invoke') return;
  const ctx = event.payload.context;
  try {
    const bytes = new Uint8Array(${JSON.stringify(bytes)});
    const uploaded = transport.invokeBinary({ requestId: 'upload', invocationId: ctx.invocationId, method: 'assets.createImage', params: { mimeType: 'image/png' } }, bytes);
    if (!uploaded.ok) throw new Error(JSON.stringify(uploaded.error));
    const read = transport.invokeBinary({ requestId: 'read', invocationId: ctx.invocationId, method: 'assets.read', params: { assetId: uploaded.result.assetId } }, new Uint8Array());
    if (!read.ok || !(read.result instanceof Uint8Array) || read.result.length !== bytes.length || !read.result.every((byte, index) => byte === bytes[index])) throw new Error('binary mismatch');
    transport.send({ type: 'complete', invocationId: ctx.invocationId, result: { data: { bytes: read.result.length, assetId: uploaded.result.assetId } } });
  } catch (error) { transport.send({ type: 'error', invocationId: ctx.invocationId, error: { code: 'PROVIDER_ERROR', message: String(error) } }); }
});
transport.invoke({ requestId: 'ready', method: 'commands.ready', params: { handlers: ['roundtrip'] } });
`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: root });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  const result = await invoke<{ data: { bytes: number; assetId: string } }>(page, "plugins_run", {
    request: { commandId: "com.example.asset-script:roundtrip", query: "binary" },
  });
  expect(result.data.bytes).toBe(bytes.length);
  await expect
    .poll(() =>
      readFile(join(native.root, "assets", result.data.assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
});
