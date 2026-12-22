import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft, PluginSummary, SolSettings, UsageRecord } from "@sol/core";
import {
  expect,
  invoke,
  nativeSettings,
  powershell,
  test,
  type NativeSession,
} from "../support/native-host";
import { sendGlobalShortcut } from "../support/native-keyboard";
import { searchInput, searchResults } from "../support/ui";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const a = `${pluginId}:engine:a`;
const b = `${pluginId}:engine:b`;
const inspect = `${pluginId}:inspect`;
const engines = [
  { id: "a", name: "A 搜索" },
  { id: "b", name: "B 搜索" },
];
const chord = "Ctrl+Alt+Shift+F10";
const hotkeyHelper = fileURLToPath(new URL("../../fixtures/hotkey-owner.ps1", import.meta.url));
const hotkeyState = () =>
  execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", hotkeyHelper, "-Probe"],
    { windowsHide: true, encoding: "utf8", timeout: 15000 },
  ).trim();
const sendKey = (pid: number) => sendGlobalShortcut(10, pid);
const run = (page: Page, commandId: string, query = "") =>
  invoke(page, "plugins_run", { request: { commandId, query } });
const usage = (page: Page, id: string) =>
  invoke<UsageRecord[]>(page, "usage_list", { limit: 80 }).then(
    (rows) => rows.find((row) => row.target === id)?.useCount ?? 0,
  );

async function install(
  page: Page,
  native: NativeSession,
  options: { detachedInspect?: boolean } = {},
) {
  const path = join(native.root, "package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifestPath = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.settingsSchema.fields.push({
    key: "engines",
    type: "list",
    item: { fields: [{ key: "name", type: "input", required: true }] },
  });
  manifest.commandTemplates = [
    {
      code: "engine",
      type: "script",
      runtime: "dist/actions.js",
      handler: "copyInput",
      itemsSetting: "engines",
      matches: [{ type: "text" }],
      afterSuccess: "keep",
    },
  ];
  if (options.detachedInspect) {
    const command = manifest.commands.find(
      (command: { code: string }) => command.code === "inspect",
    );
    command.presentation = "detached";
    delete command.detachable;
  }
  await writeFile(manifestPath, JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["clipboard:write"] });
  // 字段 DSL 的 list 没有默认值，安装后显式写入两条动态指令配置。
  await configure(page, engines);
  await save(page, { displayMode: "list", showHostCommands: false, showRecent: false });
  return path;
}
async function save(page: Page, patch: Partial<SolSettings>) {
  const current = await nativeSettings(page);
  return invoke(page, "settings_save", {
    request: { value: { ...current.value, ...patch }, expectedRevision: current.revision },
  });
}
async function configure(page: Page, entries: typeof engines) {
  const plugin = (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (row) => row.id === pluginId,
  )!;
  await invoke(page, "plugins_settings_save", {
    pluginId,
    values: { prefix: "", engines: entries },
    expectedRevision: plugin.settings.revision,
  });
}
const binding = (commandId: string, query = "") => ({
  id: "test-command",
  kind: "command" as const,
  commandId,
  target: null,
  query,
  accelerator: chord,
  enabled: true,
  title: "测试插件快捷键",
});
async function manager(page: Page) {
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  const card = page
    .locator("article")
    .filter({ has: page.getByRole("heading", { name: "插件测试工具箱", exact: true }) });
  await card.getByRole("tab", { name: "指令", exact: true }).click();
  return card;
}

test.use({ preserveClipboard: true });
test("管理指令启停与动态改名删除恢复使用稳定 ID", async ({ page, native }) => {
  await install(page, native);
  await searchInput(page).fill("排序验证");
  await expect(
    searchResults(page)
      .getByRole("option")
      .and(page.locator(`[title^="${pluginId}:"]`)),
  ).toHaveCount(4);
  const ordinaryFirst = await searchResults(page).getByRole("option").first().getAttribute("title");
  const card = await manager(page);
  const row = card.locator(`[data-command-id="${b}"]`);
  await row.getByRole("switch").click();
  await expect
    .poll(async () => (await nativeSettings(page)).value.commandPreferences[b]?.enabled)
    .toBe(false);
  await expect(run(page, b, "禁止调用")).rejects.toMatchObject({ code: "NOT_FOUND" });
  await row.getByRole("switch").click();
  await expect
    .poll(async () => (await nativeSettings(page)).value.commandPreferences[b]?.enabled)
    .toBe(true);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(searchResults(page).getByRole("option").first()).toHaveAttribute(
    "title",
    ordinaryFirst!,
  );
  expect(await usage(page, b)).toBe(0);
  await configure(page, [engines[0]!, { id: "b", name: "重命名 B" }]);
  await expect(searchResults(page).locator(`[title="${b}"]`)).toContainText("重命名 B");
  await configure(page, [engines[0]!]);
  await expect(searchResults(page).locator(`[title="${b}"]`)).toHaveCount(0);
  await configure(page, engines);
  await expect(searchResults(page).locator(`[title="${b}"]`)).toBeVisible();
  const restarted = await native.restart();
  await searchInput(restarted).fill("重启验证");
  await expect(searchResults(restarted).locator(`[title="${b}"]`)).toBeVisible();
});

test("真实插件快捷键调用 script/ui，停用删除卸载后不注册并可恢复", async ({ page, native }) => {
  const path = await install(page, native);
  await save(page, { quickActions: [binding(b, "快捷键输入")] });
  await invoke(page, "window_hide");
  sendKey(native.pid);
  await expect.poll(() => powershell("Get-Clipboard -Raw")).toBe("快捷键输入");
  await expect.poll(() => usage(page, b)).toBe(1);
  await save(page, { commandPreferences: { [b]: { enabled: false } } });
  expect(hotkeyState()).toBe("free");
  await expect(run(page, b)).rejects.toMatchObject({ code: "NOT_FOUND" });
  await save(page, { commandPreferences: {} });
  await configure(page, [engines[0]!]);
  expect((await nativeSettings(page)).value.quickActions[0]!.commandId).toBe(b);
  expect(hotkeyState()).toBe("free");
  await expect(run(page, b)).rejects.toMatchObject({ code: "NOT_FOUND" });
  await configure(page, engines);
  sendKey(native.pid);
  await expect.poll(() => usage(page, b)).toBe(2);
  await invoke(page, "plugins_enable", { pluginId, enabled: false });
  expect(hotkeyState()).toBe("free");
  await expect(run(page, b)).rejects.toMatchObject({ code: "NOT_FOUND" });
  await invoke(page, "plugins_enable", { pluginId, enabled: true });
  sendKey(native.pid);
  await expect.poll(() => usage(page, b)).toBe(3);
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  expect(hotkeyState()).toBe("free");
  expect((await nativeSettings(page)).value.quickActions[0]!.commandId).toBe(b);
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["clipboard:write"] });
  sendKey(native.pid);
  await expect.poll(() => usage(page, b)).toBe(4);
  await save(page, { quickActions: [binding(inspect, "快捷键页面")] });
  sendKey(native.pid);
  const context = native.browser.contexts()[0]!;
  await expect
    .poll(() => context.pages().some((tab) => tab.url().includes("sol-plugin.localhost")))
    .toBe(true);
  const view = context.pages().find((tab) => tab.url().includes("sol-plugin.localhost"))!;
  await expect(view.locator("pre")).toContainText('"trigger": "shortcut"');
  await expect(view.locator("pre")).toContainText("快捷键页面");
  const invocationId = JSON.parse((await view.locator("pre").textContent())!).invocationId;
  await invoke(view, "plugin_bridge", {
    request: { requestId: "complete", invocationId, method: "commands.complete", params: {} },
  });
  await expect.poll(() => usage(page, inspect)).toBe(1);
});

test("快捷动作再次按下隐藏已聚焦的分离窗口，第三次恢复", async ({ page, native }) => {
  await install(page, native, { detachedInspect: true });
  await save(page, { quickActions: [binding(inspect, "分离窗口")] });
  const context = native.browser.contexts()[0]!;
  sendKey(native.pid);
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = context.pages().find((tab) => tab.url().includes(`${pluginId}/dist/index.html`));
      return Boolean(view);
    })
    .toBe(true);
  await expect(view!.locator("pre")).toContainText('"trigger": "shortcut"');
  const state = () =>
    view!.evaluate(async () => {
      const url = new URL("./sdk.mjs", location.href).href;
      const sdk = await import(/* @vite-ignore */ url);
      return sdk.sol.window.getState();
    });
  await expect.poll(async () => (await state()).visible).toBe(true);
  await expect.poll(async () => (await state()).focused).toBe(true);
  sendKey(native.pid);
  await expect.poll(async () => (await state()).visible).toBe(false);
  sendKey(native.pid);
  await expect.poll(async () => (await state()).visible).toBe(true);
});

test("快捷中心通过名称选择插件命令并保存查询，失效绑定显示状态", async ({ page, native }) => {
  await install(page, native);
  await save(page, { quickActions: [binding(a)] });
  await invoke(page, "commands_run", { commandId: "sol:quick-center" });
  const picker = page.getByRole("combobox", { name: "搜索应用、文件、目录或命令", exact: true });
  await picker.click();
  await expect(page.getByRole("listbox").getByRole("option", { name: /A 搜索/ })).toBeVisible();
  await picker.fill("B 搜索");
  await expect(page.getByRole("listbox").getByRole("option", { name: /A 搜索/ })).toHaveCount(0);
  await page
    .getByRole("listbox")
    .getByRole("option", { name: /B 搜索/ })
    .click();
  await expect(picker).toHaveAttribute("placeholder", "B 搜索");
  await expect
    .poll(async () => (await nativeSettings(page)).value.quickActions[0]!.commandId)
    .toBe(b);
  const query = page.getByPlaceholder("搜索内容", { exact: true });
  await query.fill("选择器输入");
  await query.press("Tab");
  await expect
    .poll(async () => (await nativeSettings(page)).value.quickActions[0]!.query)
    .toBe("选择器输入");
  await configure(page, [engines[0]!]);
  const unavailableBadge = page.getByRole("button", { name: /绑定的指令不可用/ });
  await expect(unavailableBadge).toBeVisible();
  await unavailableBadge.hover();
  await expect(page.getByRole("tooltip")).toContainText("绑定的指令不可用");
  expect((await nativeSettings(page)).value.quickActions[0]!.commandId).toBe(b);
  expect(hotkeyState()).toBe("free");
});

test("系统快捷键冲突拒绝设置并保留原绑定，恢复失败仍注销失效命令", async ({ page, native }) => {
  await install(page, native);
  await save(page, { quickActions: [binding(b, "冲突回滚")] });
  await configure(page, [engines[0]!]);
  const ready = join(native.root, "hotkey.ready");
  const child = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", hotkeyHelper, "-ReadyPath", ready],
    { windowsHide: true, stdio: "ignore" },
  );
  try {
    await expect.poll(() => readFile(ready, "utf8").catch(() => null)).toBe("held");
    await configure(page, engines);
    const current = await nativeSettings(page);
    await expect(save(page, { quickActions: [binding(b, "不可保存")] })).rejects.toMatchObject({
      code: "hotkey_conflict",
    });
    expect((await nativeSettings(page)).revision).toBe(current.revision);
    expect((await nativeSettings(page)).value.quickActions[0]!.query).toBe("冲突回滚");
    // 停用后再次恢复会遇到同一系统占用；失败不保存启用状态。
    await save(page, { commandPreferences: { [b]: { enabled: false } } });
    await expect(save(page, { commandPreferences: {} })).rejects.toMatchObject({
      code: "hotkey_conflict",
    });
    await expect(run(page, b)).rejects.toMatchObject({ code: "NOT_FOUND" });
    const previous = { ...binding(b, "旧绑定仍有效"), accelerator: "Ctrl+Alt+Shift+F9" };
    await save(page, { quickActions: [previous], commandPreferences: {} });
    const active = await nativeSettings(page);
    await expect(
      save(page, { quickActions: [binding(b, "不能替换旧绑定")] }),
    ).rejects.toMatchObject({ code: "hotkey_conflict" });
    expect((await nativeSettings(page)).revision).toBe(active.revision);
    expect((await nativeSettings(page)).value.quickActions[0]).toEqual(previous);
    sendGlobalShortcut(9, native.pid);
    await expect.poll(() => powershell("Get-Clipboard -Raw")).toBe("旧绑定仍有效");
    await expect.poll(() => usage(page, b)).toBe(1);
  } finally {
    if (child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill();
      await exited;
    }
  }
  await save(page, { quickActions: [binding(b, "冲突回滚")] });
  sendKey(native.pid);
  await expect.poll(() => powershell("Get-Clipboard -Raw")).toBe("冲突回滚");
  await expect.poll(() => usage(page, b)).toBe(2);
});
