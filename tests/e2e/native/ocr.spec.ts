import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { CapabilityStatus, ImageInput, OcrResult } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-ocr";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;
const call = <T>(view: Page, invocationId: string, method: string, params: object = {}) =>
  invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `ocr-${++sequence}`, invocationId, method, params },
  });
async function ok<T>(view: Page, invocationId: string, method: string, params: object = {}) {
  const reply = await call<T>(view, invocationId, method, params);
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}
async function imageBytes(page: Page, width = 900, height = 400) {
  return page.evaluate(
    async ({ width, height }) => {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext("2d")!;
      context.fillStyle = "white";
      context.fillRect(0, 0, width, height);
      context.fillStyle = "black";
      context.font = "64px Arial";
      context.fillText("SOL OCR 12345", 80, 150);
      context.fillText("67890", 80, 310);
      const blob = await new Promise<Blob>((resolve) =>
        canvas.toBlob((blob) => resolve(blob!), "image/png"),
      );
      return Array.from(new Uint8Array(await blob.arrayBuffer()));
    },
    { width, height },
  );
}
async function upload(view: Page, bytes: number[]) {
  const reply = (await view.evaluate(
    async (bytes) =>
      (globalThis as any).__SOL_TRANSPORT__.invokeBinary(
        {
          requestId: "upload-ocr",
          method: "assets.createImage",
          params: { mimeType: "image/png" },
        },
        new Uint8Array(bytes),
      ),
    bytes,
  )) as Reply<ImageInput>;
  expect(reply).toMatchObject({ ok: true });
  return reply.result!;
}
async function install(
  page: Page,
  native: NativeSession,
  grants = ["ocr:recognize"],
  scriptBytes: number[] = [],
) {
  const path = join(native.root, "ocr-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = ["ocr:recognize"];
  manifest.commands.push({
    ...manifest.commands[1],
    code: "other",
    presentation: "detached",
    detachable: undefined,
  });
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(event => {
      if(event.type !== "invoke") return;
      const invocationId = event.payload.context.invocationId;
      const image = bridge.invokeBinary({requestId:"upload",invocationId,method:"assets.createImage",params:{mimeType:"image/png"}},new Uint8Array(${JSON.stringify(scriptBytes)}));
      const reply = image.ok ? bridge.invoke({requestId:"recognize",invocationId,method:"ocr.recognize",params:{assetId:image.result.assetId,options:{}}}) : image;
      bridge.send({type:"complete",invocationId,result:{data:{reply,assetId:image.result?.assetId}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: grants });
}
async function open(page: Page, native: NativeSession, code = "inspect") {
  const session = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:${code}`, query: "OCR" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  let view: Page | undefined;
  await expect
    .poll(async () => {
      for (const candidate of pages())
        if (
          candidate.url().includes(`${pluginId}/dist/index.html`) &&
          (await candidate
            .locator("pre")
            .textContent()
            .then((text) => text?.includes(session.sessionId)))
        ) {
          view = candidate;
          return true;
        }
      return false;
    })
    .toBe(true);
  return { ...session, view: view! };
}

test("本地 OCR 识别真实文字，块 ID 稳定且裁剪坐标回到原图", async ({ page, native }) => {
  await install(page, native);
  const { view, invocationId } = await open(page, native);
  const capabilities = await ok<CapabilityStatus[]>(view, invocationId, "host.getCapabilities", {
    features: ["ocr:recognize", "screen:record"],
  });
  expect(capabilities[0]).toMatchObject({
    supported: true,
    authorized: true,
    osPermission: "not-required",
  });
  expect(capabilities[1]).toMatchObject({
    supported: true,
    authorized: false,
    osPermission: "not-required",
  });
  const image = await upload(view, await imageBytes(view));
  const whole = await ok<OcrResult>(view, invocationId, "ocr.recognize", {
    assetId: image.assetId,
    options: {},
  });
  expect(whole.text.replace(/\s/g, "")).toContain("12345");
  expect(whole.text.replace(/\s/g, "")).toContain("67890");
  expect(whole.blocks.length).toBeGreaterThan(1);
  const params = {
    assetId: image.assetId,
    options: { language: whole.language, region: { x: 50, y: 60, width: 780, height: 140 } },
  };
  const crop = await ok<OcrResult>(view, invocationId, "ocr.recognize", params);
  expect(crop.text.replace(/\s/g, "")).toContain("12345");
  expect(crop.text).not.toContain("67890");
  const repeated = await ok<OcrResult>(view, invocationId, "ocr.recognize", params);
  expect(repeated).toEqual(crop);
  for (const block of crop.blocks) {
    expect(block.id).toMatch(/^ocr-[0-9a-f]{64}$/);
    expect(block.bounds.x).toBeGreaterThanOrEqual(50);
    expect(block.bounds.y).toBeGreaterThanOrEqual(60);
    expect(block.bounds.x + block.bounds.width).toBeLessThanOrEqual(830);
    expect(block.bounds.y + block.bounds.height).toBeLessThanOrEqual(200);
    const original = whole.blocks.find((word) => word.text === block.text);
    expect(original).toBeDefined();
    expect(Math.abs(original!.bounds.x - block.bounds.x)).toBeLessThanOrEqual(3);
    expect(Math.abs(original!.bounds.y - block.bounds.y)).toBeLessThanOrEqual(3);
  }
});

test("OCR 授权与模型可用性分开，拒绝缺模型和越界或超大图像", async ({ page, native }) => {
  await install(page, native, []);
  const first = await open(page, native);
  expect(
    await ok<CapabilityStatus[]>(first.view, first.invocationId, "host.getCapabilities", {
      features: ["ocr:recognize"],
    }),
  ).toMatchObject([{ supported: true, authorized: false }]);
  expect(
    await call(first.view, first.invocationId, "ocr.recognize", { assetId: "fake", options: {} }),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  const path = join(native.root, "ocr-package");
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["ocr:recognize"] });
  const current = await open(page, native);
  const image = await upload(current.view, await imageBytes(current.view));
  for (const options of [
    { region: { x: 0.5, y: 0, width: 1, height: 1 } },
    { region: { x: -1, y: 0, width: 1, height: 1 } },
    { region: { x: 0, y: 0, width: 901, height: 400 } },
    { region: { x: 0, y: 0, width: 1, height: 0 } },
    { language: "bad!" },
    { extra: true },
  ])
    expect(
      await call(current.view, current.invocationId, "ocr.recognize", {
        assetId: image.assetId,
        options,
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(
    await call(current.view, current.invocationId, "ocr.recognize", {
      assetId: image.assetId,
      options: { language: "zu-ZA" },
    }),
  ).toMatchObject({ ok: false, error: { code: "NOT_FOUND" } });
  // Windows OCR 在本机报告 MaxImageDimension=10000；资产服务仍接受这张图片。
  const large = await upload(current.view, await imageBytes(current.view, 10001, 400));
  expect(
    await call(current.view, current.invocationId, "ocr.recognize", {
      assetId: large.assetId,
      options: {},
    }),
  ).toMatchObject({ ok: false, error: { code: "QUOTA_EXCEEDED" } });
});

test("OCR 取消后可以再次识别，跨会话和旧 invocation 不读获准资产", async ({ page, native }) => {
  await install(page, native);
  const first = await open(page, native);
  const image = await upload(first.view, await imageBytes(first.view));
  const before = (await readFile(join(native.root, "assets", image.assetId))).length;
  expect(
    await first.view.evaluate(
      async ({ assetId, invocationId }) => {
        const { sol } = await import(new URL("./sdk.mjs", location.href).href);
        const controller = new AbortController();
        const pending = sol.ocr
          .recognize(assetId, {}, { invocationId, signal: controller.signal })
          .then(
            () => "delivered",
            (error: any) => error.code,
          );
        await Promise.resolve();
        controller.abort();
        return pending;
      },
      { assetId: image.assetId, invocationId: first.invocationId },
    ),
  ).toBe("CANCELLED");
  await expect
    .poll(
      async () =>
        (
          await call<OcrResult>(first.view, first.invocationId, "ocr.recognize", {
            assetId: image.assetId,
            options: {},
          })
        ).ok,
    )
    .toBe(true);
  expect((await readFile(join(native.root, "assets", image.assetId))).length).toBe(before);
  const second = await open(page, native, "other");
  expect(
    await call(second.view, second.invocationId, "ocr.recognize", {
      assetId: image.assetId,
      options: {},
    }),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  const changed = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "new OCR" },
  });
  expect(changed.invocationId).not.toBe(first.invocationId);
  expect(
    await call(first.view, first.invocationId, "ocr.recognize", {
      assetId: image.assetId,
      options: {},
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
});

test("QuickJS 调用本地 OCR 返回实际文字，结束后回收图像", async ({ page, native }) => {
  await install(page, native, ["ocr:recognize"], await imageBytes(page));
  const result = await invoke<{ data: { reply: Reply<OcrResult>; assetId: string } }>(
    page,
    "plugins_run",
    { request: { commandId: `${pluginId}:copy-input`, query: "OCR" } },
  );
  expect(result.data.reply).toMatchObject({ ok: true });
  expect(result.data.reply.result!.text.replace(/\s/g, "")).toContain("12345");
  await expect
    .poll(() =>
      readFile(join(native.root, "assets", result.data.assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
});
