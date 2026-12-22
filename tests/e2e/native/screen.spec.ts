import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { CaptureSelection, CaptureSource, ImageInput } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";
import { sendGlobalShortcut } from "../support/native-keyboard";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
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
  for (const name of ["sol.plugin.json", "dist", "public"])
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
      const created=bridge.invoke({requestId:"create",invocationId,method:"screen.createSelection",params:{selection:{sourceId:"fake",mode:"region",rect:{x:0,y:0,width:10,height:10}}}});
      bridge.send({type:"complete",invocationId,result:{data:{created}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{handlers:["copyInput"]}});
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
for (const [directory, command] of [
  ["screenshot", "capture"],
  ["screen-recorder", "record"],
] as const) {
  test(`${directory} 拖动选区时保持进入时的显示器画面`, async ({ page, native }) => {
    const source = fileURLToPath(new URL(`../../../plugins/${directory}/`, import.meta.url));
    const path = join(native.root, directory);
    await mkdir(path);
    for (const name of ["sol.plugin.json", "dist", "public"])
      await cp(join(source, name), join(path, name), { recursive: true });
    const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
    const { token } = await invoke<{ token: string }>(page, "plugins_prepare", { path });
    await invoke(page, "plugins_install", { token, permissions: manifest.permissions });
    const window = await target(native);
    try {
      await invoke(page, "plugins_run", {
        request: { commandId: `${manifest.id}:${command}`, query: "" },
      });
      const view = () =>
        native.browser
          .contexts()[0]!
          .pages()
          .find((p) => p.url().includes(`${manifest.id}/dist/`));
      await expect.poll(() => !!view()).toBe(true);
      const overlay = view()!;
      const frame = overlay.locator("div.pointer-events-none > canvas").first();
      await expect(frame).toBeVisible();
      const sample = () =>
        frame.evaluate((el: HTMLCanvasElement) => {
          const rect = el.getBoundingClientRect();
          return {
            full: Math.round(rect.width) === innerWidth && Math.round(rect.height) === innerHeight,
            rgb: Array.from(el.getContext("2d")!.getImageData(480, 200, 1, 1).data.slice(0, 3)),
          };
        });
      const before = await sample();
      expect(before).toEqual({ full: true, rgb: [16, 192, 64] });
      await window.move();
      const scale = await overlay.evaluate(() => devicePixelRatio);
      const selectTarget = async () => {
        await overlay.mouse.move(220 / scale, 140 / scale);
        await overlay.mouse.down();
        await overlay.mouse.move(720 / scale, 540 / scale, { steps: 5 });
        await overlay.mouse.up();
      };
      await selectTarget();
      expect(await sample()).toEqual(before);
      const toolbar = overlay.locator(".fixed.z-30").filter({ has: overlay.getByTitle(/^取消/) });
      await expect(toolbar).toBeVisible();
      const box = await toolbar.boundingBox();
      expect(box!.x).toBeGreaterThanOrEqual(9);
      expect(box!.x + box!.width).toBeLessThanOrEqual(await overlay.evaluate(() => innerWidth));
      if (command === "capture") {
        await overlay.getByTitle("贴图置顶到屏幕").click();
        const pinned = overlay.getByAltText("贴图");
        await expect(pinned).toBeVisible();
        const pixel = await pinned.evaluate(async (img: HTMLImageElement) => {
          await img.decode();
          const ctx = document.createElement("canvas").getContext("2d")!;
          ctx.drawImage(img, 260, 60, 1, 1, 0, 0, 1, 1);
          return Array.from(ctx.getImageData(0, 0, 1, 1).data.slice(0, 3));
        });
        expect(pixel).toEqual(before.rgb);
      } else {
        await overlay.getByText("开始录制", { exact: true }).click();
        expect(await sample()).toEqual(before);
        await overlay.keyboard.press("Escape");
      }
      await overlay.keyboard.press("Escape");
      await expect(frame).toBeHidden();
      await invoke(page, "plugins_run", {
        request: { commandId: `${manifest.id}:${command}`, query: "" },
      });
      await expect(frame).toBeVisible();
      expect((await sample()).rgb).toEqual([240, 32, 16]);
      if (command === "record") {
        await selectTarget();
        await overlay.getByText("开始录制", { exact: true }).click();
        const stop = overlay.getByText("结束录制", { exact: true });
        await expect(stop).toBeVisible();
        await expect(frame).toHaveCount(0);
        await stop.click();
      }
    } finally {
      await window.stop();
    }
  });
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

test.describe("连续截图", () => {
  test("等待切页后从启动器和快捷键继续截图，按顺序复制全部 PNG", async ({ page, native }) => {
    const source = fileURLToPath(new URL("../../../plugins/screenshot/", import.meta.url));
    const path = join(native.root, "screenshot-package");
    await mkdir(path);
    for (const name of ["sol.plugin.json", "dist", "public"])
      await cp(join(source, name), join(path, name), { recursive: true });
    const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
    const prepared = await invoke<{ token: string }>(page, "plugins_prepare", { path });
    await invoke(page, "plugins_install", {
      token: prepared.token,
      permissions: manifest.permissions,
    });
    const commandId = "com.sol.screenshot:capture";
    const snapshot = await nativeSettings(page);
    await invoke(page, "settings_save", {
      request: {
        expectedRevision: snapshot.revision,
        value: {
          ...snapshot.value,
          quickActions: [
            {
              id: "capture",
              kind: "command",
              commandId,
              target: null,
              query: "",
              accelerator: "Ctrl+Alt+Shift+F9",
              enabled: true,
              title: "截图",
            },
          ],
        },
      },
    });
    const probe = await target(native);
    try {
      await invoke(page, "plugins_run", { request: { commandId } });
      const overlay = () =>
        native.browser
          .contexts()[0]!
          .pages()
          .find((p) => p.url().includes("com.sol.screenshot/dist/index.html"));
      await expect.poll(() => !!overlay()).toBe(true);
      const view = overlay()!;
      // 系统剪贴板会被同时运行的其他实例采集，截图用例只检查交给宿主的 PNG。
      await view.evaluate(() => {
        const bridge = (globalThis as any).__SOL_TRANSPORT__;
        const invoke = bridge.invoke;
        bridge.subscribe(({ type }: { type: string }) => {
          if (type === "leave") document.body.dataset.leaveHeight = String(innerHeight);
        });
        bridge.invoke = async (request: any) => {
          if (request.method !== "clipboard.writePaths") return invoke(request);
          const names = [];
          for (const item of request.params.items) {
            const reply = await bridge.invokeBinary(
              {
                ...request,
                requestId: crypto.randomUUID(),
                method: "assets.read",
                params: { assetId: item.snapshotAssetId },
              },
              new Uint8Array(),
            );
            const bitmap = await createImageBitmap(new Blob([reply.result]));
            bitmap.close();
            names.push(item.name);
          }
          document.body.dataset.copied = names.join(",");
          return { requestId: request.requestId, ok: true, result: null };
        };
      });
      const select = async () => {
        await expect(view.getByText("拖拽框选")).toBeVisible();
        await view.mouse.move(100, 100);
        await view.mouse.down();
        await view.mouse.move(220, 190, { steps: 5 });
        await view.mouse.up();
      };
      await select();
      const toggle = view.getByRole("button", { name: "连续截图", exact: true });
      const confirm = view.getByTitle(/\(Enter/);
      await expect(toggle).toHaveAttribute("aria-pressed", "false", { timeout: 2500 });
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
      await view.keyboard.press("Escape");
      await expect(view.getByText("已截 0 张")).toBeVisible();
      await view.getByText("截下一张").click();
      await select();
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
      await confirm.click();
      await expect(view.getByText("已截 1 张")).toBeVisible();
      await expect(view.getByText("拖拽框选")).toBeHidden();
      await probe.move();
      await invoke(page, "window_show");
      await invoke(page, "plugins_run", { request: { commandId } });
      await expect(view.getByText("拖拽框选")).toBeVisible();
      await expect(view.getByText("已截 1 张")).toBeVisible({ timeout: 2000 });
      expect(Number(await view.locator("body").getAttribute("data-leave-height"))).toBeLessThan(60);
      await select();
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
      await confirm.click();
      await expect(view.getByText("已截 2 张")).toBeVisible({ timeout: 2500 });
      sendGlobalShortcut(9, native.pid);
      await select();
      expect(Number(await view.locator("body").getAttribute("data-leave-height"))).toBeLessThan(60);
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
      await view.getByTitle("取消 (Esc)").click();
      await expect(view.getByText("已截 2 张")).toBeVisible();
      await view.getByText("截下一张").click();
      await select();
      await confirm.click();
      await expect(view.getByText("已截 3 张")).toBeVisible();
      await view.getByRole("button", { name: "结束并复制" }).click();
      await expect(view.locator("body")).toHaveAttribute(
        "data-copied",
        "Sol-001.png,Sol-002.png,Sol-003.png",
      );
      await expect(view.getByRole("button", { name: "结束并复制" })).toBeHidden();
      await invoke(page, "plugins_run", { request: { commandId } });
      await select();
      await expect(toggle).toHaveAttribute("aria-pressed", "false");
      await toggle.click();
      await confirm.click();
      await view.getByText("截下一张").click();
      await select();
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-pressed", "false");
      await confirm.click();
      await expect(view.locator("body")).toHaveAttribute("data-copied", "Sol-001.png,Sol-002.png");
    } finally {
      await probe.stop();
    }
  });
});

test("屏幕 API 在读取系统来源之前拒绝未授权调用", async ({ page, native }) => {
  await install(page, native, []);
  const { view, invocationId } = await open(page, native);
  for (const method of ["screen.sources", "screen.createSelection", "screen.capture"]) {
    expect(await call(view, invocationId, method)).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
  }
});

test("获准屏幕调用拒绝旧 invocation、伪造句柄和非整数矩形", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const { view, invocationId } = await open(page, native);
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

test("获准 script 仍不能自行签发捕获句柄", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const result = await invoke<{ data: { created: Reply<unknown> } }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input`, query: "screen" },
  });
  expect(result.data.created).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
});

test("WGC 捕获真实窗口及物理区域，移动后句柄失效且资产跨会话隔离", async ({ page, native }) => {
  await install(page, native, ["screen:capture"]);
  const { view, invocationId } = await open(page, native);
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
    await invoke(page, "plugins_stop", { pluginId });
    await expect.poll(() => view.isClosed()).toBe(true);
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
