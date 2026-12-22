import { execFile } from "node:child_process";
import { cp, mkdir, readFile, writeFile, access } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type { UsageRecord } from "@sol/core";
import { expect, invoke, powershell, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const sdkPath = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const icon = fileURLToPath(
  new URL("../../../apps/desktop/src-tauri/icons/32x32.png", import.meta.url),
);
const picker = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
const execute = promisify(execFile);
const sourceId = "com.sol.call-source";
const targetId = "com.sol.call-target";
const nodes = Array.from({ length: 8 }, (_, index) => `${targetId}:node${index}`);
const targets = [
  `${targetId}:echo`,
  `${targetId}:ask`,
  `${targetId}:hang`,
  `${targetId}:missing`,
  ...nodes,
];
type Reply = { ok: boolean; result?: any; error?: { code: string; message: string } };
let sequence = 0;

async function install(
  page: Page,
  root: string,
  sourcePermissions = ["commands:call", "files:read"],
) {
  const sdk = await readFile(sdkPath, "utf8");
  const bundled = sdk.replace(/^export \{[^\n]+\};?$/m, "");
  for (const [id, source] of [
    [sourceId, true],
    [targetId, false],
  ] as const) {
    const path = join(root, id);
    await mkdir(path);
    for (const name of ["dist", "public", "sol.plugin.json"])
      await cp(join(fixture, name), join(path, name), { recursive: true });
    await writeFile(join(path, "dist/sdk.mjs"), sdk);
    await writeFile(
      join(path, "dist/index.html"),
      '<!doctype html><pre></pre><input placeholder="保留草稿"><script type="module" src="./calls.mjs"></script>',
    );
    await writeFile(
      join(path, "dist/calls.mjs"),
      `import { sol } from './sdk.mjs'; globalThis.sol = sol;
      sol.lifecycle.onEnter(ctx => { globalThis.ctx = ctx; document.querySelector('pre').textContent = JSON.stringify(ctx); }); sol.commands.ready();`,
    );
    const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
    manifest.id = id;
    manifest.name = source ? "调用方" : "目标方";
    const prefix = manifest.settingsSchema.fields.find(
      (field: { key: string }) => field.key === "prefix",
    );
    prefix.value = source ? "source-private" : "target-private";
    manifest.permissions = source
      ? ["commands:call", "files:read"]
      : ["commands:call", "files:read", "files:write"];
    manifest.scopes = {
      commands: source ? [...targets, `${sourceId}:page`] : [...nodes, `${sourceId}:drive`],
    };
    const ui = {
      code: "page",
      name: "调用页面",
      type: "ui",
      entry: "dist/index.html",
      detachable: true,
    };
    const script = {
      type: "script",
      runtime: "dist/actions.js",
      afterSuccess: "hide",
      argsSchema: { type: "object" },
      resultSchema: { type: "object" },
    };
    manifest.commands = source
      ? [
          ui,
          { ...ui, code: "other", name: "其他会话" },
          { ...script, code: "drive", name: "script 调用", handler: "drive" },
        ]
      : [
          { ...script, code: "echo", name: "script 返回", handler: "echo" },
          { ...script, code: "hang", name: "等待取消", handler: "hang" },
          {
            ...ui,
            code: "ask",
            name: "ui 返回",
            detachable: false,
            argsSchema: {
              type: "object",
              properties: { value: { type: "string" } },
              required: ["value"],
              additionalProperties: false,
            },
            resultSchema: {
              type: "object",
              properties: { value: { type: "string" } },
              required: ["value"],
              additionalProperties: false,
            },
          },
          ...nodes.map((id) => ({ ...script, code: id.split(":")[1], name: id, handler: "relay" })),
        ];
    await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
    const actions = source
      ? `sol.commands.register('drive', ctx => sol.commands.call(ctx.args.commandId, ctx.args.call || {}, { invocationId: ctx.invocationId, timeoutMs: ctx.args.timeoutMs || 10000 }));`
      : `sol.commands.register('echo', async ctx => {
          if (ctx.args.malformed) return { unexpected: true };
          const data = { value: ctx.args.value || ctx.query, trigger: ctx.trigger, prefix: (await sol.settings.get()).values.prefix };
          if (ctx.input) data.input = ctx.input;
          if (ctx.input?.kind === 'image') data.bytes = (await sol.assets.read(ctx.input.assetId)).length;
          if (ctx.input?.kind === 'paths') {
            const token = ctx.input.items[0].pathToken;
            data.text = await sol.files.readText(token, 'forward.txt', { invocationId: ctx.invocationId });
            try { await sol.files.writeText(token, 'forward.txt', 'wrong', true, { invocationId: ctx.invocationId }); }
            catch (error) { data.writeDenied = error.code; }
          }
          return { data };
        });
        sol.commands.register('hang', () => new Promise(() => {}));
        sol.commands.register('relay', ctx => { const [next, ...rest] = ctx.args.plan; return sol.commands.call(next, { args: { plan: rest, ...ctx.args.next } }, { invocationId: ctx.invocationId, timeoutMs: 10000 }); });`;
    await writeFile(
      join(path, "dist/actions.js"),
      `(function(){${bundled}\n${actions}\nsol.commands.ready();})();`,
    );
    const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
    await invoke(page, "plugins_install", {
      token: draft.token,
      permissions: source ? sourcePermissions : manifest.permissions,
    });
  }
}

async function open(page: Page, native: NativeSession, code = "page") {
  const result = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${sourceId}:${code}`, query: code },
  });
  const view = await content(native, sourceId, result.invocationId);
  return { ...result, view };
}

async function content(native: NativeSession, id: string, invocation?: string) {
  const pages = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((tab) => tab.url().includes(`${id}/dist/index.html`));
  await expect.poll(() => pages().length).toBeGreaterThan(0);
  if (invocation) {
    let selected: Page | undefined;
    await expect
      .poll(async () => {
        for (const candidate of pages()) {
          if ((await candidate.locator("pre").textContent())?.includes(invocation)) {
            selected = candidate;
            return true;
          }
        }
        return false;
      })
      .toBe(true);
    return selected!;
  }
  return pages()[pages().length - 1]!;
}

function request(
  view: Page,
  invocationId: string | undefined,
  method: string,
  params: object = {},
  requestId = `call-${++sequence}`,
  timeoutMs?: number,
) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: {
      requestId,
      invocationId,
      method,
      params,
      ...(timeoutMs === undefined ? {} : { timeoutMs }),
    },
  });
}
function call(
  source: Awaited<ReturnType<typeof open>>,
  code: string,
  args: object = {},
  requestId?: string,
  timeoutMs?: number,
  input?: object,
) {
  return request(
    source.view,
    source.invocationId,
    "commands.call",
    { commandId: `${targetId}:${code}`, call: { args, ...(input ? { input } : {}) } },
    requestId,
    timeoutMs,
  );
}
async function context(view: Page) {
  await expect(view.locator("pre")).toContainText('"invocationId"');
  return JSON.parse((await view.locator("pre").textContent())!);
}
function children(native: NativeSession) {
  return Number(
    powershell(
      `@(Get-CimInstance Win32_Process -Filter "ParentProcessId = ${native.pid} AND Name = 'app.exe'" | Where-Object CommandLine -Like '*--sol-script-host*').Count`,
    ),
  );
}

test("重新加载页面后恢复当前调用上下文", async ({ page, native }) => {
  await install(page, native.root);
  const source = await open(page, native);
  await source.view.reload();
  await expect(source.view.locator("pre")).toContainText(source.invocationId);
});

test("UI 与 QuickJS 真实程序调用 script，不应用目标隐藏策略且不计目标使用", async ({
  page,
  native,
}) => {
  await install(page, native.root);
  const source = await open(page, native);
  expect(
    await request(source.view, undefined, "host.getCapabilities", { features: ["commands:call"] }),
  ).toMatchObject({
    ok: true,
    result: [{ feature: "commands:call", supported: true, authorized: true }],
  });
  expect(await call(source, "echo", { malformed: true })).toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
  const reply = await call(source, "echo", { value: "来自 UI" });
  expect(reply).toMatchObject({
    ok: true,
    result: { data: { value: "来自 UI", trigger: "plugin", prefix: "target-private" } },
  });
  await expect(page.getByText("调用页面", { exact: true })).toBeVisible();
  expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
  const script = await invoke(page, "plugins_run", {
    request: {
      commandId: `${sourceId}:drive`,
      args: { commandId: `${targetId}:echo`, call: { args: { value: "来自 QuickJS" } } },
    },
  });
  expect(script).toMatchObject({
    type: "script",
    data: { value: "来自 QuickJS", trigger: "plugin" },
  });
  expect(
    (await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 }))
      .map((record) => record.target)
      .sort(),
  ).toEqual([`${sourceId}:drive`, `${sourceId}:page`].sort());
  await expect.poll(() => children(native)).toBe(0);
});

test("UI call 独立呈现并校验结果，幂等完成、失败和页面销毁分别结束等待", async ({
  page,
  native,
}) => {
  await install(page, native.root);
  const source = await open(page, native);
  await source.view.getByPlaceholder("保留草稿").fill("原页面草稿");
  const waiting = call(source, "ask", { value: "参数" });
  const target = await content(native, targetId);
  const first = await context(target);
  expect(first.args).toEqual({ value: "参数" });
  await expect(page.getByText("调用页面", { exact: true })).toBeVisible();
  expect(
    await request(target, first.invocationId, "commands.complete", {
      result: { data: { value: 1 } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  const result = { data: { value: "正确结果" } };
  expect(await request(target, first.invocationId, "commands.complete", { result })).toMatchObject({
    ok: true,
  });
  expect(await waiting).toEqual(expect.objectContaining({ ok: true, result }));
  expect(await request(target, first.invocationId, "commands.complete", { result })).toMatchObject({
    ok: true,
  });
  expect(
    await request(target, first.invocationId, "commands.complete", {
      result: { data: { value: "不同" } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  expect(
    await request(target, first.invocationId, "commands.complete", {
      result: { data: { value: 1 } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  for (let index = 0; index < 20; index++) {
    const repeated = call(source, "ask", { value: `连续调用 ${index}` });
    await expect.poll(async () => (await context(target)).args.value).toBe(`连续调用 ${index}`);
    const current = await context(target);
    expect(
      await request(target, current.invocationId, "commands.complete", { result }),
    ).toMatchObject({ ok: true });
    expect(await repeated).toMatchObject({ ok: true, result });
    expect(target.isClosed()).toBe(false);
  }
  const failed = call(source, "ask", { value: "新参数" });
  await expect.poll(async () => (await context(target)).args.value).toBe("新参数");
  const second = await context(target);
  expect(await request(target, first.invocationId, "commands.complete", { result })).toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  expect(
    await request(target, second.invocationId, "commands.fail", {
      error: { code: "NETWORK_ERROR", message: "private credentials must not escape" },
    }),
  ).toMatchObject({ ok: true });
  expect(await failed).toMatchObject({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "插件执行失败" },
  });
  expect(target.isClosed()).toBe(false);
  await expect(source.view.getByPlaceholder("保留草稿")).toHaveValue("原页面草稿");
  const closed = call(source, "ask", { value: "关闭目标" });
  await expect.poll(async () => (await context(target)).invocationId).not.toBe(second.invocationId);
  await request(target, undefined, "window.close").catch(() => undefined);
  expect(await closed).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
  expect(source.view.isClosed()).toBe(false);
});

test("授权、scope、schema、循环和八级上限在执行前拒绝", async ({ page, native }) => {
  await install(page, native.root, []);
  let source = await open(page, native);
  expect(await call(source, "echo")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await invoke(page, "plugins_enable", { pluginId: sourceId, enabled: false });
  const manifestPath = join(native.root, sourceId, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.version = "0.1.1";
  await writeFile(manifestPath, JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", {
    path: join(native.root, sourceId),
  });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: ["commands:call", "files:read"],
  });
  await invoke(page, "plugins_enable", { pluginId: sourceId, enabled: true });
  source = await open(page, native);
  expect(
    await request(source.view, source.invocationId, "commands.call", {
      commandId: "com.sol.other:run",
      call: { args: {} },
    }),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  expect(await call(source, "missing")).toMatchObject({ ok: false, error: { code: "NOT_FOUND" } });
  expect(
    await request(source.view, source.invocationId, "commands.open", {
      commandId: `${targetId}:echo`,
      call: {},
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(await call(source, "ask", { value: 1 })).toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
  expect(
    await request(source.view, source.invocationId, "commands.call", {
      commandId: `${sourceId}:page`,
      call: { args: {} },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(await call(source, "node0", { plan: [nodes[0]] })).toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  expect(await call(source, "node0", { plan: nodes.slice(1) })).toMatchObject({
    ok: false,
    error: { code: "QUOTA_EXCEEDED" },
  });
  await expect.poll(() => children(native)).toBe(0);
  await invoke(page, "plugins_enable", { pluginId: targetId, enabled: false });
  expect(await call(source, "echo")).toMatchObject({
    ok: false,
    error: { code: "NOT_FOUND" },
  });
});

test("SDK 超时、取消、调用替换及 script 调用方禁用均清理实际目标", async ({ page, native }) => {
  await install(page, native.root);
  const source = await open(page, native);
  const hung = call(source, "hang", {}, "hung", 3000);
  await expect.poll(() => children(native)).toBe(1);
  expect(await hung).toMatchObject({ ok: false, error: { code: "TIMEOUT" } });
  await expect.poll(() => children(native)).toBe(0);
  await expect(
    invoke(page, "plugins_run", {
      request: {
        commandId: `${sourceId}:drive`,
        args: { commandId: `${targetId}:hang`, timeoutMs: 200, call: { args: {} } },
      },
    }),
  ).rejects.toMatchObject({ code: "TIMEOUT" });
  await expect.poll(() => children(native)).toBe(0);
  const cancelled = call(source, "ask", { value: "取消" }, "cancel-ui");
  const target = await content(native, targetId);
  await request(source.view, undefined, "bridge.cancel", { requestId: "cancel-ui" });
  expect(await cancelled).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
  await expect.poll(() => target.isClosed()).toBe(true);
  const replaced = call(source, "ask", { value: "旧调用" }, "replace-ui");
  const old = await content(native, targetId);
  await invoke(page, "plugins_run", {
    request: { commandId: `${sourceId}:page`, query: "替换调用方" },
  });
  expect((await replaced).ok).toBe(false);
  await expect.poll(() => old.isClosed()).toBe(true);
  const script = expect(
    invoke(page, "plugins_run", {
      request: {
        commandId: `${sourceId}:drive`,
        args: { commandId: `${targetId}:ask`, call: { args: { value: "等待 UI" } } },
      },
    }),
  ).rejects.toMatchObject({ code: "CANCELLED" });
  const orphan = await content(native, targetId);
  await invoke(page, "plugins_enable", { pluginId: sourceId, enabled: false });
  await script;
  await expect.poll(() => orphan.isClosed()).toBe(true);
  await expect.poll(() => children(native)).toBe(0);
});

test("图片和文件通过宿主副本与新只读令牌转授，其他会话不能借用", async ({ page, native }) => {
  await install(page, native.root);
  const source = await open(page, native);
  const bytes = Array.from(await readFile(icon));
  const image = await source.view.evaluate(async (bytes) => {
    const sol = (globalThis as any).sol;
    return sol.assets.createImage({ bytes: new Uint8Array(bytes), mimeType: "image/png" });
  }, bytes);
  const input = {
    kind: "image",
    assetId: image.assetId,
    mimeType: "image/png",
    width: 2,
    height: 2,
  };
  const metadata = await request(source.view, undefined, "assets.info", { assetId: image.assetId });
  input.width = metadata.result.width;
  input.height = metadata.result.height;
  const forwarded = await call(source, "echo", {}, undefined, undefined, input);
  expect(forwarded).toMatchObject({ ok: true, result: { data: { bytes: bytes.length } } });
  expect(forwarded.result.data.input.assetId).not.toBe(image.assetId);
  await expect
    .poll(() =>
      access(join(native.root, "assets", forwarded.result.data.input.assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
  const other = await open(page, native, "other");
  expect(await call(other, "echo", {}, undefined, undefined, input)).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await writeFile(join(native.files, "forward.txt"), "文件转授");
  const selected = request(source.view, source.invocationId, "files.select", {
    options: { mode: "directory", access: "read" },
  });
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      picker,
      "-ProcessId",
      String(native.pid),
      "-Directory",
      native.files,
    ],
    { windowsHide: true, timeout: 15000 },
  );
  const original = (await selected).result[0];
  const paths = await call(source, "echo", {}, undefined, undefined, {
    kind: "paths",
    items: [original],
  });
  expect(paths).toMatchObject({
    ok: true,
    result: { data: { text: "文件转授", writeDenied: "PERMISSION_DENIED" } },
  });
  expect(paths.result.data.input.items[0].pathToken).not.toBe(original.pathToken);
  expect(await readFile(join(native.files, "forward.txt"), "utf8")).toBe("文件转授");
  expect(
    await call(other, "echo", {}, undefined, undefined, { kind: "paths", items: [original] }),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
});

test("open 按 UI 呈现复用页面，启动后脱离调用方生命周期", async ({ page, native }) => {
  await install(page, native.root);
  const source = await open(page, native);
  const opened = await request(source.view, source.invocationId, "commands.open", {
    commandId: `${targetId}:ask`,
    call: { args: { value: "进入目标" } },
  });
  expect(opened).toMatchObject({ ok: true, result: { reused: false } });
  const target = await content(native, targetId, opened.result.invocationId);
  expect(
    await invoke(target, "plugin_bridge", {
      request: { requestId: "presentation", method: "host.getInfo", params: {} },
    }),
  ).toMatchObject({ ok: true, result: { presentation: "embedded" } });
  await target.getByPlaceholder("保留草稿").fill("目标草稿");
  const reopened = await request(source.view, source.invocationId, "commands.open", {
    commandId: `${targetId}:ask`,
    call: {},
  });
  expect(reopened).toMatchObject({
    ok: true,
    result: {
      reused: true,
      sessionId: opened.result.sessionId,
      invocationId: opened.result.invocationId,
    },
  });
  await invoke(page, "plugins_run", {
    request: { commandId: `${sourceId}:page` },
  });
  const migrated = call(source, "ask", { value: "复用并迁移" });
  await expect.poll(async () => (await context(target)).args.value).toBe("复用并迁移");
  expect(await request(target, undefined, "host.getInfo")).toMatchObject({
    ok: true,
    result: { presentation: "detached" },
  });
  await expect(target.getByPlaceholder("保留草稿")).toHaveValue("目标草稿");
  await expect(page.getByText("调用页面", { exact: true })).toBeVisible();
  expect(
    await request(target, (await context(target)).invocationId, "commands.complete", {
      result: { data: { value: "迁移后返回" } },
    }),
  ).toMatchObject({ ok: true });
  expect(await migrated).toMatchObject({ ok: true, result: { data: { value: "迁移后返回" } } });
  await invoke(page, "plugins_enable", { pluginId: sourceId, enabled: false });
  expect(target.isClosed()).toBe(false);
  await expect(target.getByPlaceholder("保留草稿")).toHaveValue("目标草稿");
  expect(await request(target, undefined, "host.getInfo")).toMatchObject({ ok: true });
});

test("QuickJS 等待 UI 完成，目标替换和调用方关闭终止关联调用", async ({ page, native }) => {
  await install(page, native.root);
  const completed = invoke(page, "plugins_run", {
    request: {
      commandId: `${sourceId}:drive`,
      args: { commandId: `${targetId}:ask`, call: { args: { value: "script 等待" } } },
    },
  });
  const target = await content(native, targetId);
  const first = await context(target);
  expect(
    await request(target, first.invocationId, "commands.complete", {
      result: { data: { value: "UI 返回" } },
    }),
  ).toMatchObject({ ok: true });
  expect(await completed).toMatchObject({ type: "script", data: { value: "UI 返回" } });
  expect(await request(target, undefined, "host.getInfo")).toMatchObject({ ok: true });
  await expect.poll(() => children(native)).toBe(0);
  const source = await open(page, native);
  const replaced = call(source, "ask", { value: "即将替换" });
  await expect.poll(async () => (await context(target)).invocationId).not.toBe(first.invocationId);
  const next = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${targetId}:ask`, args: { value: "用户新调用" } },
  });
  expect(await replaced).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  expect(target.isClosed()).toBe(false);
  expect((await context(target)).invocationId).toBe(next.invocationId);
  expect(
    await request(target, next.invocationId, "commands.fail", {
      error: { code: "PROVIDER_ERROR", message: "private provider details" },
    }),
  ).toMatchObject({ ok: true });
  const shell = native.browser
    .contexts()[0]!
    .pages()
    .find((tab) => tab.url().includes(`sessionId=${next.sessionId}`))!;
  await expect(shell.locator("header")).toContainText("ui 返回");
  await expect(shell.getByText("private provider details", { exact: true })).toHaveCount(0);
  const closed = call(source, "ask", { value: "关闭调用方" });
  await expect.poll(async () => (await context(target)).invocationId).not.toBe(next.invocationId);
  const closedReply = closed.catch(() => null);
  await request(source.view, undefined, "window.close").catch(() => undefined);
  await closedReply;
  await expect.poll(() => target.isClosed()).toBe(true);
  await expect.poll(() => source.view.isClosed()).toBe(true);
});

test("安装授权页面展示精确指令范围，取消预览不授予调用权限", async ({ page, native }) => {
  await install(page, native.root, []);
  const manifestPath = join(native.root, sourceId, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.version = "0.1.1";
  await writeFile(manifestPath, JSON.stringify(manifest));
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page.getByRole("button", { name: "插件配置", exact: true }).click();
  await page.getByRole("menuitem", { name: "导入构建目录", exact: true }).click();
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      picker,
      "-ProcessId",
      String(native.pid),
      "-Directory",
      join(native.root, sourceId),
    ],
    { windowsHide: true, timeout: 15000 },
  );
  const dialog = page.getByRole("dialog", { name: "安装插件" });
  const scopes = dialog.locator("span[title]");
  await expect(scopes).toHaveCount([...targets, `${sourceId}:page`].length);
  expect(
    await scopes.evaluateAll((nodes) =>
      nodes.map((node) => ({
        id: node.getAttribute("title"),
        name: node.textContent?.trim(),
      })),
    ),
  ).toEqual([
    { id: `${targetId}:echo`, name: "script 返回" },
    { id: `${targetId}:ask`, name: "ui 返回" },
    { id: `${targetId}:hang`, name: "等待取消" },
    { id: `${targetId}:missing`, name: `${targetId}:missing` },
    ...nodes.map((id) => ({ id, name: id })),
    { id: `${sourceId}:page`, name: "调用页面" },
  ]);
  await expect(
    page.getByRole("checkbox", { name: "commands:call", exact: true }),
  ).not.toBeChecked();
  await page.getByRole("button", { name: "取消", exact: true }).click();
  const source = await open(page, native);
  expect(await call(source, "echo")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
});
