import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { IconAsset, IconRequest, InvocationContext, PathGrant, ProcessEntry } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-icons";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;
function call<T>(view: Page, method: string, params: object = {}) {
  return invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `icons-${++sequence}`, method, params },
  });
}
function resolve(view: Page, source: IconRequest["source"], size = 32) {
  return call<IconAsset>(view, "icons.resolve", { request: { source, size } });
}
async function prepare(native: NativeSession, id = pluginId) {
  const path = join(native.root, id);
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = id;
  manifest.permissions = ["icons:read", "process:list"];
  manifest.icon = "assets/icon.svg";
  await writeFile(
    join(path, manifest.icon),
    '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><path fill="#f02010" d="M0 0h20v20H0z"/><path fill="#10c040" d="M20 0h20v20H20z"/></svg>',
  );
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge=globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type,payload})=>{if(type!=="invoke")return;
      const invocationId=payload.context.invocationId;
      const icon=bridge.invoke({requestId:"icon",method:"icons.resolve",params:{request:{source:{kind:"plugin",pluginId:"${id}"},size:32}}});
      const metadata=icon.ok?bridge.invoke({requestId:"info",method:"assets.info",params:{assetId:icon.result.assetId}}):null;
      bridge.send({type:"complete",invocationId,result:{data:{icon,metadata}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{handlers:["copyInput"]}});
  })();`,
  );
  return path;
}
async function install(page: Page, path: string, permissions = ["icons:read"]) {
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions });
}
async function open(page: Page, native: NativeSession, id = pluginId, input?: object) {
  const started = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${id}:inspect`, query: "icons", input },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${id}/dist/index.html`));
  const view = pages().find((page) => page.url().includes(`${id}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(started.invocationId);
  return view;
}
async function pixels(view: Page, asset: IconAsset) {
  const url = await call<{ url: string; token: string }>(view, "assets.getUrl", {
    assetId: asset.assetId,
  });
  expect(url.ok).toBe(true);
  const result = await view.evaluate(async (url) => {
    const image = await createImageBitmap(await (await fetch(url)).blob());
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const ctx = canvas.getContext("2d")!;
    ctx.drawImage(image, 0, 0);
    const data = ctx.getImageData(0, 0, image.width, image.height).data;
    const colors = new Set<string>();
    let visible = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3]) visible++;
      colors.add(Array.from(data.slice(i, i + 4)).join(","));
    }
    const sample = [0.25, 0.75].map((x) =>
      Array.from(
        ctx.getImageData(Math.floor(image.width * x), Math.floor(image.height / 2), 1, 1).data,
      ),
    );
    const dimensions = { width: image.width, height: image.height };
    image.close();
    return { ...dimensions, visible, colors: colors.size, sample };
  }, url.result!.url);
  await call(view, "assets.releaseUrl", { token: url.result!.token });
  return result;
}

test("清单真实 SVG 像素、DPI、缓存持有和跨会话隔离", async ({ page, native }) => {
  const path = await prepare(native);
  await install(page, path, []);
  let view = await open(page, native);
  expect(await resolve(view, { kind: "plugin", pluginId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.version = "0.1.1";
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await install(page, path);
  view = await open(page, native);
  const asset = (await view.evaluate(async (pluginId) => {
    const sdk = await import(/* @vite-ignore */ new URL("./sdk.mjs", location.href).href);
    return sdk.sol.icons.resolve({ source: { kind: "plugin", pluginId }, size: 32 });
  }, pluginId)) as IconAsset;
  const physical = Math.ceil(32 * (await view.evaluate(() => devicePixelRatio)));
  expect(asset).toMatchObject({
    width: physical,
    height: Math.ceil(physical / 2),
    source: "plugin",
  });
  const actual = await pixels(view, asset);
  expect(actual.sample).toEqual([
    [240, 32, 16, 255],
    [16, 192, 64, 255],
  ]);
  const repeated = await resolve(view, { kind: "plugin", pluginId });
  expect(repeated.result).toEqual(asset);
  await call(view, "assets.release", { assetId: asset.assetId });
  expect(await call(view, "assets.info", { assetId: asset.assetId })).toMatchObject({
    ok: true,
    result: { mimeType: "image/png" },
  });
  const otherId = `${pluginId}.other`;
  await install(page, await prepare(native, otherId));
  const other = await open(page, native, otherId);
  expect(await call(other, "assets.info", { assetId: asset.assetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const own = await resolve(other, { kind: "plugin", pluginId });
  expect(own.result!.assetId).not.toBe(asset.assetId);
  expect((await pixels(other, own.result!)).sample).toEqual(actual.sample);
  await call(view, "assets.release", { assetId: asset.assetId });
  expect(await call(view, "assets.info", { assetId: asset.assetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  for (const size of [0, -1, 1.5, 129, "32", null])
    expect(
      await call(view, "icons.resolve", {
        request: { source: { kind: "plugin", pluginId }, size },
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  for (const source of [
    { kind: "plugin", pluginId, path: "assets/private.json" },
    { kind: "path", path: path },
    { kind: "file-type", name: "" },
    { kind: "file-type", name: "a/b.txt" },
    { kind: "system", object: "unknown" },
  ])
    expect(await call(view, "icons.resolve", { request: { source, size: 32 } })).toMatchObject({
      ok: false,
      error: { code: "INVALID_ARGUMENT" },
    });
  expect(await resolve(view, { kind: "plugin", pluginId: "missing.plugin" })).toMatchObject({
    ok: false,
    error: { code: "NOT_FOUND" },
  });
  const script = await invoke<{ data: { icon: Reply<IconAsset>; metadata: Reply<unknown> } }>(
    page,
    "plugins_run",
    {
      request: { commandId: `${pluginId}:copy-input`, query: "icon" },
    },
  );
  expect(script.data.icon).toMatchObject({
    ok: true,
    result: { source: "plugin", width: physical },
  });
  expect(script.data.metadata).toMatchObject({
    ok: true,
    result: { mimeType: "image/png", width: physical },
  });
});

test("真实应用、默认浏览器与系统图标，进程权限和出生标识复核", async ({ page, native }) => {
  const path = await prepare(native);
  await install(page, path);
  let view = await open(page, native);
  const processes = await resolve(view, {
    kind: "process",
    process: { pid: native.pid, startedAt: "windows-filetime:1" },
  });
  expect(processes).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.version = "0.1.1";
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await install(page, path, ["icons:read", "process:list"]);
  view = await open(page, native);
  const snapshot = () =>
    invoke<{ apps: { id: string; name: string }[] }>(page, "search_candidates", {
      text: "sol e2e probe",
      compact: "sole2eprobe",
      targets: [],
    });
  await expect
    .poll(async () => (await snapshot()).apps.some((app) => app.name === "Sol E2E Probe"))
    .toBe(true);
  const app = (await snapshot()).apps.find((app) => app.name === "Sol E2E Probe")!;
  expect(app).toBeTruthy();
  for (const source of [
    { kind: "application", appId: app.id },
    { kind: "default-browser" },
    { kind: "file-type", name: "e2e-probe.pdf" },
    ...["file", "folder", "text"].map((object) => ({ kind: "system", object })),
  ] as IconRequest["source"][]) {
    const reply = await resolve(view, source);
    expect(reply, JSON.stringify({ source, reply })).toMatchObject({
      ok: true,
      result: { source: "native" },
    });
    const actual = await pixels(view, reply.result!);
    expect(actual.visible).toBeGreaterThan(0);
    expect(actual.colors).toBeGreaterThan(1);
  }
  expect(await resolve(view, { kind: "application", appId: "unknown" })).toMatchObject({
    ok: false,
    error: { code: "NOT_FOUND" },
  });
  const worker = spawn(process.execPath, ["-e", "setInterval(()=>{},1000)"], { windowsHide: true });
  const exited = once(worker, "exit");
  try {
    const list = await call<ProcessEntry[]>(view, "process.list", { query: {} });
    const entry = list.result!.find((entry) => entry.pid === worker.pid)!;
    expect(entry).toBeTruthy();
    const reference = { pid: entry.pid, startedAt: entry.startedAt };
    const asset = await resolve(view, { kind: "process", process: reference });
    expect(asset.ok).toBe(true);
    expect((await pixels(view, asset.result!)).visible).toBeGreaterThan(0);
    const birth = BigInt(entry.startedAt.split(":")[1]!);
    expect(
      await resolve(view, {
        kind: "process",
        process: { ...reference, startedAt: `windows-filetime:${birth + 1n}` },
      }),
    ).toMatchObject({ ok: false, error: { code: "TARGET_CHANGED" } });
    worker.kill();
    await exited;
    expect(await resolve(view, { kind: "process", process: reference })).toMatchObject({
      ok: false,
      error: { code: expect.stringMatching(/TARGET_UNAVAILABLE|TARGET_CHANGED/) },
    });
  } finally {
    if (worker.exitCode === null && worker.signalCode === null) worker.kill();
  }
});

test("获准图片路径返回真实缩略图，宿主和旧会话令牌不越权", async ({ page, native }) => {
  await install(page, await prepare(native));
  let view = await open(page, native);
  const file = join(native.files, "thumbnail.png");
  const bytes = await view.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 80;
    canvas.height = 40;
    const ctx = canvas.getContext("2d")!;
    ctx.fillStyle = "#f02010";
    ctx.fillRect(0, 0, 40, 40);
    ctx.fillStyle = "#10c040";
    ctx.fillRect(40, 0, 40, 40);
    const blob = await new Promise<Blob>((resolve) =>
      canvas.toBlob((blob) => resolve(blob!), "image/png"),
    );
    return Array.from(new Uint8Array(await blob.arrayBuffer()));
  });
  await writeFile(file, new Uint8Array(bytes));
  const grants = await invoke<PathGrant[]>(page, "paths_inspect", {
    paths: [file, join(native.files, "项目计划.txt"), join(native.files, "项目资料")],
  });
  const hostToken = grants[0]!.token;
  if (!hostToken) throw new Error("host did not grant thumbnail path");
  expect(await resolve(view, { kind: "path", pathToken: hostToken })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  view = await open(page, native, pluginId, {
    kind: "paths",
    items: grants.map((grant) => ({
      kind: grant.kind === "directory" ? "folder" : "file",
      pathToken: grant.token,
      name: "ignored",
      displayPath: "ignored",
      availability: "available",
    })),
  });
  const context = JSON.parse(await view.locator("pre").innerText()) as InvocationContext;
  if (context.input?.kind !== "paths") throw new Error("missing path input");
  const pathToken = context.input.items[0]!.pathToken;
  const reply = await resolve(view, { kind: "path", pathToken });
  expect(reply.ok).toBe(true);
  expect((await pixels(view, reply.result!)).sample).toEqual([
    [240, 32, 16, 255],
    [16, 192, 64, 255],
  ]);
  for (const item of context.input.items.slice(1)) {
    const icon = await resolve(view, { kind: "path", pathToken: item.pathToken });
    expect(icon.ok).toBe(true);
    expect((await pixels(view, icon.result!)).visible).toBeGreaterThan(0);
  }
  const otherId = `${pluginId}.other`;
  await install(page, await prepare(native, otherId));
  const other = await open(page, native, otherId);
  expect(await resolve(other, { kind: "path", pathToken })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await call(view, "window.close").catch(() => undefined);
  await expect.poll(() => view.isClosed()).toBe(true);
  view = await open(page, native);
  expect(await resolve(view, { kind: "path", pathToken })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
});
