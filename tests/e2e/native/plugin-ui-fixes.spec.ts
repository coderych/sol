import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginSessionInfo, PluginSummary } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";
import { inspectNativeMenu, nativeMenuAction } from "../support/native-menu";
import { headerMenu, headerMenus } from "../support/header-menu";

const execute = promisify(execFile);
const demoId = "com.sol.sdk-demo";
const pages = (native: NativeSession) => native.browser.contexts()[0]!.pages();
async function open(page: Page, native: NativeSession, code = "demo") {
  const result = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${demoId}:${code}` },
  });
  let content: Page | undefined;
  await expect
    .poll(() => {
      content = pages(native).find(
        (candidate) =>
          candidate.url().includes(`${demoId}/dist/index.html`) && !candidate.isClosed(),
      );
      return !!content;
    })
    .toBe(true);
  await expect(content!.getByRole("heading", { name: "SDK 能力演示", exact: true })).toBeVisible();
  return { ...result, content: content! };
}

test("插件管理精简 Header，导入选择器不隐藏，Esc 返回", async ({ page, native }) => {
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...current.value, blurPolicy: "always" },
      expectedRevision: current.revision,
    },
  });
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await expect(page.locator("header")).toContainText("设置");
  await expect(page.getByRole("button", { name: "插件管理", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await page.screenshot({ path: test.info().outputPath("settings-page.png") });
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "分离窗口", exact: true })).toBeVisible();
  await expect(page.locator('[data-slot="dropdown-menu-content"]')).toHaveCount(0);
  expect(headerMenus(native)).toHaveLength(0);
  await page.getByRole("button", { name: "添加插件", exact: true }).click();
  await page.getByRole("menuitem", { name: "导入构建目录", exact: true }).click();
  await page.waitForTimeout(800); // 超过立即失焦隐藏的窗口，确认原生选择器持有保护。
  expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url)),
      String(native.pid),
      native.root,
      "2",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect(page.getByRole("button", { name: "添加插件", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
});

test("插件管理随设置分离和收回，入口复用分离窗口及栏目", async ({ page, native }) => {
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  const newPage = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const settings = await newPage;
  const manager = settings.getByRole("button", { name: "插件管理", exact: true });
  await expect(manager).toHaveAttribute("aria-current", "page");
  await expect(settings.getByRole("button", { name: "添加插件", exact: true })).toBeVisible();
  await settings.getByRole("button", { name: "常规", exact: true }).click();
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await expect(manager).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await settings.getByRole("button", { name: "取消分离", exact: true }).click();
  await expect(page.getByRole("button", { name: "插件管理", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await page.keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
});

test("插件内容与 Header 的 Esc 都返回，插件可以显式禁用，独立配置页同样有效", async ({
  page,
  native,
}) => {
  let session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).fill("Esc 默认返回");
  await session.content.keyboard.press("Escape").catch((cause) => {
    if (!session.content.isClosed()) throw cause;
  });
  await expect.poll(() => session.content.isClosed()).toBe(true);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  session = await open(page, native);
  await page.locator("header").click();
  await page.keyboard.press("Escape");
  await expect.poll(() => session.content.isClosed()).toBe(true);
  session = await open(page, native);
  await session.content.getByRole("button", { name: "窗口与 UI", exact: true }).click();
  await session.content.getByLabel("Esc 返回", { exact: true }).uncheck();
  await session.content.getByRole("button", { name: /应用 Esc 开关/ }).click();
  await expect
    .poll(
      async () =>
        (await invoke<PluginSessionInfo>(page, "plugin_session", { sessionId: session.sessionId }))
          .escapeEnabled,
    )
    .toBe(false);
  await session.content.getByLabel("演示文字", { exact: true }).focus();
  await session.content.keyboard.press("Escape");
  await page.locator("header").click();
  await page.keyboard.press("Escape");
  expect(session.content.isClosed()).toBe(false);
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" });
  await invoke(page, "plugins_settings_open", { pluginId: demoId });
  let settings: Page | undefined;
  await expect
    .poll(() => {
      settings = pages(native).find((candidate) =>
        candidate.url().includes(`${demoId}/dist/settings.html`),
      );
      return !!settings;
    })
    .toBe(true);
  await expect(settings!.getByRole("heading", { name: "SDK 能力演示", exact: true })).toBeVisible();
  await settings!.getByLabel("演示文字", { exact: true }).focus();
  await settings!.keyboard.press("Escape").catch((error) => {
    // Closing on keydown can destroy the CDP target before Playwright sends keyup.
    if (!settings!.isClosed()) throw error;
  });
  await expect.poll(() => settings!.isClosed()).toBe(true);
});

test("分离页面不裁切，Header 控件靠右，尺寸与草稿保留", async ({ page, native }) => {
  const session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).fill("分离保留草稿");
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "detach" });
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = pages(native).find((candidate) =>
        candidate.url().includes(`sessionId=${session.sessionId}`),
      );
      return !!shell;
    })
    .toBe(true);
  await expect(shell!.locator("header")).toContainText("SDK 能力演示");
  const region = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/plugin-window-region.ps1", import.meta.url)),
      String(native.pid),
      test.info().outputPath("detached-window.png"),
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  const windows = JSON.parse(region.stdout);
  expect(windows).toContainEqual(
    expect.objectContaining({
      kind: 3,
      corner: false,
      center: true,
      nonClientRendering: 0,
    }),
  );
  await expect(session.content.getByLabel("演示文字", { exact: true })).toHaveValue("分离保留草稿");
  const geometry = await shell!.evaluate(() => ({
    width: innerWidth,
    controls: document.querySelector(".sol-window-controls")!.getBoundingClientRect().right,
    content: {
      x: document.querySelector("section")!.getBoundingClientRect().x,
      y: document.querySelector('[data-slot="plugin-content"]')!.getBoundingClientRect().y,
      width: document.querySelector("section")!.getBoundingClientRect().width,
      height:
        document.querySelector("section")!.getBoundingClientRect().bottom -
        document.querySelector('[data-slot="plugin-content"]')!.getBoundingClientRect().y,
    },
  }));
  expect(geometry.width - geometry.controls).toBeLessThan(20);
  await expect
    .poll(() =>
      session.content.evaluate((width) => Math.abs(innerWidth - width), geometry.content.width - 4),
    )
    .toBeLessThanOrEqual(1);
  const scale = await shell!.evaluate(() => devicePixelRatio);
  const probe = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/plugin-content-bounds.ps1", import.meta.url)),
      String(native.pid),
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  const children = JSON.parse(probe.stdout) as Array<{
    x: number;
    y: number;
    width: number;
    height: number;
  }>;
  const actual = children.find(
    (child) =>
      Math.abs(child.width - (geometry.content.width - 4) * scale) <= 1 &&
      Math.abs(child.height - (geometry.content.height - 2) * scale) <= 1,
  );
  expect(actual).toBeDefined();
  expect(Math.abs(actual!.x - (geometry.content.x + 2) * scale)).toBeLessThanOrEqual(1);
  expect(Math.abs(actual!.y - geometry.content.y * scale)).toBeLessThanOrEqual(1);
  await shell!.screenshot({ path: test.info().outputPath("detached-header.png") });
  await session.content.screenshot({ path: test.info().outputPath("detached-content.png") });
  await shell!.locator("header").click();
  await shell!.keyboard.press("Escape");
  await expect.poll(() => session.content.isClosed()).toBe(true);
});

test("独立 demo 包可安装，官方版脚本、资产和密钥入口可运行", async ({ page, native }) => {
  const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
  expect(plugins.find((plugin) => plugin.id === demoId)).toMatchObject({ official: true });
  const archive = fileURLToPath(
    new URL("../../../plugins/sdk-demo/artifacts/sdk-demo-0.1.0.zip", import.meta.url),
  );
  const draft = await invoke<{ token: string; permissions: string[] }>(page, "plugins_prepare", {
    path: archive,
  });
  expect(draft.permissions).not.toContain("developer:manage");
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find(
      (plugin) => plugin.id === "com.example.sdk-demo",
    ),
  ).toMatchObject({ official: false });
  const session = await open(page, native);
  await session.content.getByRole("button", { name: /调用脚本并等待结果/ }).click();
  await expect(
    session.content.getByText('"message": "Hello from Sol SDK"', { exact: false }),
  ).toBeVisible();
  await session.content.getByRole("button", { name: "图片与资产", exact: true }).click();
  await session.content.getByRole("button", { name: /创建示例图片/ }).click();
  await expect(session.content.getByAltText("SDK 资产预览")).toBeVisible();
  await expect(session.content.getByRole("button", { name: /创建示例图片/ })).toBeEnabled();
  await expect(session.content.locator('[role="alert"]')).toHaveCount(0);
  await session.content.getByRole("button", { name: "配置与存储", exact: true }).click();
  await session.content.getByLabel("演示密钥", { exact: true }).fill("only-a-demo-secret");
  await session.content.getByRole("button", { name: /保存演示密钥/ }).click();
  await expect(session.content.getByLabel("演示密钥", { exact: true })).toHaveValue("");
  await session.content.getByRole("button", { name: /读取演示密钥/ }).click();
  await expect(session.content.getByText('"exists": true', { exact: false })).toBeVisible();
  expect(await session.content.locator("body").innerText()).not.toContain("only-a-demo-secret");
  await invoke(session.content, "plugin_bridge", {
    request: {
      requestId: "demo-secret-cleanup",
      method: "settings.removeSecret",
      params: { field: "demoSecret" },
    },
  });
});

test("SDK 内容菜单仍可打开，Header 直接取消分离保留草稿和调用", async ({ page, native }) => {
  const session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).fill("菜单和取消分离保留");
  const count = pages(native).length;
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  let menu = await headerMenu(native);
  expect((await inspectNativeMenu(native.pid)).menus).toHaveLength(0);
  expect(pages(native)).toHaveLength(count + 1);
  await expect(session.content.locator("sol-host-menu")).toHaveCount(0);
  await menu.keyboard.press("Escape");
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
  expect(session.content.isClosed()).toBe(false);
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await headerMenu(native);
  await nativeMenuAction(native.pid, "outside");
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
  expect(session.content.isClosed()).toBe(false);
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = pages(native).find((candidate) =>
        candidate.url().includes(`sessionId=${session.sessionId}`),
      );
      return !!shell;
    })
    .toBe(true);
  await expect(shell!.locator("header")).toContainText("SDK 能力演示");
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await expect((await headerMenu(native)).getByRole("menuitem").first()).toContainText("取消分离");
  await (await headerMenu(native)).keyboard.press("Escape");
  await shell!.getByRole("button", { name: "取消分离", exact: true }).click();
  await expect.poll(() => shell!.isClosed()).toBe(true);
  await expect(page.locator("header")).toContainText("SDK 能力演示");
  await expect(session.content.getByLabel("演示文字", { exact: true })).toHaveValue(
    "菜单和取消分离保留",
  );
  expect(await invoke(page, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    sessionId: session.sessionId,
    presentation: "embedded",
  });
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: { value: { ...current.value, theme: "dark" }, expectedRevision: current.revision },
  });
  const probe = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/plugin-content-bounds.ps1", import.meta.url)),
      String(native.pid),
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  const bounds = (JSON.parse(probe.stdout) as { x: number; y: number }[]).find(
    (child) => child.y > 0,
  )!;
  const scale = await session.content.evaluate(() => devicePixelRatio);
  await session.content.locator("body").click({ button: "right", position: { x: 5, y: 5 } });
  menu = await headerMenu(native);
  const label = await menu.evaluate(() => window.__TAURI_INTERNALS__.metadata.currentWindow.label);
  const position = await invoke<{ x: number; y: number }>(page, "plugin:window|inner_position", {
    label,
  });
  const ownerPosition = await invoke<{ x: number; y: number }>(
    page,
    "plugin:window|inner_position",
    { label: "main" },
  );
  await expect(menu.locator("html")).toHaveClass("dark");
  await menu.screenshot({ path: test.info().outputPath("webview-menu-dark.png") });
  expect(Math.abs(position.x - ownerPosition.x - bounds.x - 5 * scale)).toBeLessThanOrEqual(3);
  expect(Math.abs(position.y - ownerPosition.y - bounds.y - 5 * scale)).toBeLessThanOrEqual(3);
  await menu.keyboard.press("Escape");
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
  expect(session.content.isClosed()).toBe(false);
});
