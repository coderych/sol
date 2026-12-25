import { fileURLToPath } from "node:url";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft, PluginSummary, UsageRecord } from "@sol/core";
import { expect, invoke, powershell, test } from "../support/native-host";
import { searchInput, searchResults } from "../support/ui";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const copyId = pluginId + ":copy-input";
const inspectId = pluginId + ":inspect";
const streamId = pluginId + ":stream";

async function install(page: Page, permissions: string[], path = fixture) {
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  expect(draft.id).toBe(pluginId);
  await invoke(page, "plugins_install", { token: draft.token, permissions });
  const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
  const toolbox = plugins.find((plugin) => plugin.id === pluginId)!;
  expect(toolbox.commands.map((command) => command.id)).toEqual([copyId, inspectId, streamId]);
  return toolbox;
}

async function copyFixture(root: string) {
  const target = join(root, "package");
  await mkdir(target);
  for (const name of ["dist", "public", "sol.plugin.json"]) {
    await cp(join(fixture, name), join(target, name), { recursive: true });
  }
  return target;
}

function run(page: Page, commandId: string, query = "") {
  return invoke<{ type: string; sessionId: string; invocationId: string; reused: boolean }>(
    page,
    "plugins_run",
    { request: { commandId, query } },
  );
}

test.describe("真实 QuickJS 与系统剪贴板", () => {
  test.use({ preserveClipboard: true });
  test("同包 script 使用保存的配置复制输入并记录一次使用", async ({ page }) => {
    const plugin = await install(page, ["clipboard:write"]);
    await invoke(page, "plugins_settings_save", {
      pluginId,
      values: { prefix: "M2: " },
      expectedRevision: plugin.settings.revision,
    });
    await searchInput(page).fill("真实调用");
    await searchResults(page)
      .getByRole("option", { name: /复制输入/ })
      .click();
    await expect.poll(() => powershell("Get-Clipboard -Raw")).toBe("M2: 真实调用");
    await expect
      .poll(
        async () =>
          (await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 })).find(
            (row) => row.target === copyId,
          )?.useCount,
      )
      .toBe(1);
  });
  test("拒绝写入授权后原剪贴板不变且不记录成功", async ({ page }) => {
    await install(page, []);
    powershell("Set-Clipboard -Value 'sol-test-before'");
    await expect(run(page, copyId, "denied")).rejects.toMatchObject({ code: "PERMISSION_DENIED" });
    expect(powershell("Get-Clipboard -Raw")).toBe("sol-test-before");
    const records = await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 });
    expect(records.some((row) => row.target === copyId)).toBe(false);
  });
});

test("页面分离保留草稿、滚动与调用，新输入才替换调用", async ({ page, native }) => {
  await install(page, []);
  const first = await run(page, inspectId, "首次输入");
  const context = native.browser.contexts()[0]!;
  const content = () => context.pages().find((tab) => tab.url().includes("sol-plugin.localhost"));
  await expect
    .poll(() => context.pages().map((tab) => tab.url()))
    .toContainEqual(expect.stringContaining("sol-plugin.localhost"));
  const view = content()!;
  await expect(view.locator("pre")).toContainText(first.invocationId);
  const draft = view.getByPlaceholder("输入草稿，再分离窗口");
  await draft.fill("未保存");
  const viewport = view.locator('[data-slot="scroll-area-viewport"]');
  const scroll = 160;
  await expect
    .poll(() =>
      viewport.evaluate((el, offset) => {
        el.scrollTop = offset;
        return el.scrollTop;
      }, scroll),
    )
    .toBe(scroll);
  await viewport.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );
  await invoke(page, "plugin_control", { sessionId: first.sessionId, action: "detach" });
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", {
        label: `plugin-window-${first.sessionId}`,
      }),
    )
    .toBe(true);
  await expect(draft).toHaveValue("未保存");
  await expect.poll(() => viewport.evaluate((el) => el.scrollTop)).toBe(scroll);
  const reused = await run(page, inspectId);
  expect(reused).toMatchObject({ reused: true, invocationId: first.invocationId });
  const next = await run(page, inspectId, "替换输入");
  expect(next.sessionId).toBe(first.sessionId);
  expect(next.invocationId).not.toBe(first.invocationId);
  await expect(view.locator("pre")).toContainText(next.invocationId);
  const bridge = (method: string, invocationId: string, params: object = {}) =>
    invoke(view, "plugin_bridge", { request: { requestId: "test", invocationId, method, params } });
  await expect(bridge("settings.get", first.invocationId)).resolves.toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  await expect(bridge("commands.complete", next.invocationId)).resolves.toMatchObject({ ok: true });
  await expect(bridge("commands.complete", next.invocationId)).resolves.toMatchObject({ ok: true });
  await expect(bridge("commands.fail", next.invocationId)).resolves.toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  await expect(invoke(view, "plugins_list")).rejects.toBeDefined();
  const records = await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 });
  expect(records.find((row) => row.target === inspectId)?.useCount).toBe(2);
});

async function installEditor(page: Page, directory: string) {
  const path = fileURLToPath(new URL(`../../../plugins/${directory}/`, import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  expect(draft.permissions).not.toContain("commands:call");
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
}

test("window.create 从 Markdown 笔记库打开独立工作区", async ({ page, native }) => {
  await installEditor(page, "markdown-editor");
  const command = "com.sol.markdown:editor";
  const views = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((tab) => tab.url().includes("com.sol.markdown/dist/index.html"));
  const first = await run(page, command);
  await expect.poll(() => views().length).toBe(1);
  const main = views()[0]!;
  await main.getByRole("button", { name: "展开侧边栏" }).click();
  await main.locator(".sol-workspace").click();
  await main
    .getByRole("menu")
    .getByText("我的笔记")
    .click({ modifiers: ["Control"] });
  await expect.poll(() => views().length).toBe(2);
  const other = views().find((view) => view !== main)!;
  await expect(other.locator(".sol-workspace")).toHaveText("我的笔记");
  await expect(
    invoke(other, "plugin_bridge", {
      request: { requestId: "state", method: "window.getState", params: {} },
    }),
  ).resolves.toMatchObject({ ok: true, result: { presentation: "detached" } });
  await expect(run(page, command)).resolves.toMatchObject({
    reused: true,
    sessionId: first.sessionId,
  });
});

test("window.create 创建独立窗口，普通调用仍复用主会话", async ({ page, native }) => {
  await install(page, []);
  const views = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((tab) => tab.url().includes(`${pluginId}/dist/index.html`));
  const first = await run(page, inspectId);
  await expect.poll(() => views().length).toBe(1);
  const main = views()[0]!;
  const draft = (view: Page) => view.getByPlaceholder("输入草稿，再分离窗口");
  await expect(main.locator("pre")).toContainText(first.invocationId);
  await draft(main).fill("主窗口草稿");
  let requestId = 0;
  const create = (params: object) =>
    invoke(main, "plugin_bridge", {
      request: { requestId: `new-window-${++requestId}`, method: "window.create", params },
    });
  await expect(create({ query: "无效字段" })).resolves.toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
  await expect(create({})).resolves.toMatchObject({ ok: true });
  await expect.poll(() => views().length).toBe(2);
  const copy = views().find((view) => view !== main)!;
  await expect(copy.locator("pre")).toContainText('"trigger": "window"');
  await draft(copy).fill("独立窗口草稿");
  await expect(create({})).resolves.toMatchObject({ ok: true });
  await expect.poll(() => views().length).toBe(3);
  const blank = views().find((view) => view !== main && view !== copy)!;
  await expect(draft(blank)).toHaveValue("");
  await expect(run(page, inspectId)).resolves.toMatchObject({
    reused: true,
    sessionId: first.sessionId,
  });
  await expect(draft(main)).toHaveValue("主窗口草稿");
  // 内嵌页关闭会保活，分离后关闭才能验证主会话销毁后的行为。
  await invoke(page, "plugin_control", { sessionId: first.sessionId, action: "detach" });
  await invoke(main, "plugin_bridge", {
    request: { requestId: "close", method: "window.close", params: {} },
  }).catch(() => {});
  await expect.poll(() => main.isClosed()).toBe(true);
  await expect.poll(() => views().length).toBe(2);
  await expect(draft(copy)).toHaveValue("独立窗口草稿");
  await expect(run(page, inspectId)).resolves.toMatchObject({ reused: false });
  await expect.poll(() => views().length).toBe(3);
});

test("独立设置页复用窗口，共用宿主配置且不计指令使用", async ({ page, native }) => {
  await install(page, []);
  await invoke(page, "plugins_settings_open", { pluginId });
  const pages = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((tab) => tab.url().includes(`${pluginId}/dist/settings.html`));
  await expect.poll(() => pages().length).toBe(1);
  const input = pages()[0]!.getByRole("textbox");
  await input.fill("来自独立设置");
  await pages()[0]!.getByRole("button", { name: "保存" }).click();
  await expect
    .poll(
      async () =>
        (await invoke<PluginSummary[]>(page, "plugins_list")).find(
          (plugin) => plugin.id === pluginId,
        )?.settings.values.prefix,
    )
    .toBe("来自独立设置");
  await invoke(page, "plugins_settings_open", { pluginId });
  expect(pages()).toHaveLength(1);
  expect(await invoke(page, "usage_list", { limit: 80 })).toEqual([]);
});

test("UI 就绪超时关闭子页面，保留可用启动器和空历史", async ({ page, native }) => {
  const path = await copyFixture(native.root);
  await writeFile(join(path, "dist/index.html"), "<!doctype html><title>未握手的插件</title>");
  await install(page, [], path);
  await expect(run(page, inspectId)).rejects.toMatchObject({ code: "TIMEOUT" });
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await expect.poll(() => native.browser.contexts()[0]!.pages().length).toBe(1);
  expect(await invoke(page, "usage_list", { limit: 80 })).toEqual([]);
});

test("取消草稿、拒绝篡改与降级安装保留配置", async ({ page, native }) => {
  const installed = await install(page, []);
  await invoke(page, "plugins_settings_save", {
    pluginId,
    expectedRevision: installed.settings.revision,
    values: { prefix: "保留" },
  });
  const path = await copyFixture(native.root);
  const manifestPath = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  const prepare = () => invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  const activate = (token: string) => invoke(page, "plugins_install", { token, permissions: [] });
  manifest.version = "0.2.0";
  await writeFile(manifestPath, JSON.stringify(manifest));
  const staged = join(native.root, "plugins/.staging");
  const draft = await prepare();
  expect(draft.digest).toMatch(/^[0-9a-f]{64}$/);
  await invoke(page, "plugins_discard", { token: draft.token });
  await expect(activate(draft.token)).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
  const changed = await prepare();
  await writeFile(join(staged, changed.token, "dist/actions.js"), "throw new Error()");
  await expect(activate(changed.token)).rejects.toMatchObject({ code: "CONFLICT" });
  manifest.version = "0.0.9";
  await writeFile(manifestPath, JSON.stringify(manifest));
  // 硬切后版本只用于安装目录与市场更新比较，安装入口不拒绝降级；配置跨版本保留。
  await expect(activate((await prepare()).token)).resolves.toBeNull();
  expect(await readdir(staged)).toEqual([]);
  const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
  expect(plugins.find((plugin) => plugin.id === pluginId)).toMatchObject({
    version: "0.0.9",
    settings: { values: { prefix: "保留" } },
  });
  await expect(run(page, inspectId)).resolves.toMatchObject({ type: "ui" });
});

test("helper 每次使用新全局，崩溃、旧响应、禁用和执行超时均回收进程", async ({ page, native }) => {
  test.setTimeout(80_000);
  const path = await copyFixture(native.root);
  await cp(
    fileURLToPath(new URL("../../fixtures/script-helper.js", import.meta.url)),
    join(path, "dist/actions.js"),
  );
  await install(page, [], path);
  for (let i = 0; i < 2; i++) {
    await expect(run(page, copyId)).resolves.toMatchObject({
      type: "script",
      data: { count: 1, prefix: "" },
    });
  }
  const children = () =>
    Number(
      powershell(
        `@(Get-CimInstance Win32_Process -Filter "ParentProcessId = ${native.pid} AND Name = 'app.exe'" | Where-Object CommandLine -Like '*--sol-script-host*').Count`,
      ),
    );
  await expect(run(page, copyId, "crash")).rejects.toMatchObject({ code: "IO_ERROR" });
  expect(children()).toBe(0);
  await expect(run(page, copyId, "stale")).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
  expect(children()).toBe(0);
  const cancelled = expect(run(page, copyId, "hang")).rejects.toMatchObject({ code: "CANCELLED" });
  await expect.poll(children).toBe(1);
  await invoke(page, "plugins_enable", { pluginId, enabled: false });
  await cancelled;
  expect(children()).toBe(0);
  await invoke(page, "plugins_enable", { pluginId, enabled: true });
  await expect(run(page, copyId, "hang")).rejects.toMatchObject({ code: "TIMEOUT" });
  expect(children()).toBe(0);
  const records = await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 });
  expect(records.find((row) => row.target === copyId)?.useCount).toBe(2);
});
