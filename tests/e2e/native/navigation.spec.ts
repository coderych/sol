import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft } from "@sol/core";
import { expect, invoke, test } from "../support/native-host";

test("页面返回、重复打开与后台消息保持一致的导航", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  const search = page.getByRole("combobox", { name: "搜索应用", exact: true });
  const settings = page.getByRole("navigation", { name: "设置", exact: true });
  const open = async () => {
    const result = await invoke<{ sessionId: string }>(page, "plugins_run", {
      request: { commandId: "com.sol.clipboard:history" },
    });
    await expect(search).toBeHidden();
    await expect(page.getByRole("button", { name: "返回上一页", exact: true })).toBeVisible();
    return result.sessionId;
  };
  const content = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .find(
        (candidate) =>
          candidate.url().includes("com.sol.clipboard/dist/index.html") && !candidate.isClosed(),
      )!;

  // 搜索 → 设置 → 剪贴板，标题栏返回与 ESC 一样回到设置。
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  await expect(settings).toBeVisible();
  let sessionId = await open();
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(settings).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(search).toBeVisible();

  // 剪贴板 → 设置 → 标题栏返回，恢复剪贴板内容和它的输入焦点。
  sessionId = await open();
  await invoke(page, "plugin_control", { sessionId, action: "host-settings" });
  await expect(settings).toBeVisible();
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(settings).toBeHidden();
  await expect.poll(() => content().evaluate(() => document.visibilityState)).toBe("visible");
  await expect.poll(() => content().evaluate(() => document.hasFocus())).toBe(true);
  await content().keyboard.press("Escape");
  await expect(search).toBeVisible();

  // 同一个页面重复打开，ESC 只需返回一次。
  await open();
  sessionId = await open();
  await content().keyboard.press("Escape");
  await expect(search).toBeVisible();

  // 已隐藏的剪贴板发来延迟显示、ESC 或关闭，不能覆盖当前设置页。
  sessionId = await open();
  await invoke(page, "plugin_control", { sessionId, action: "host-settings" });
  await expect(settings).toBeVisible();
  await invoke(page, "plugin_control", { sessionId, action: "visibility", value: true });
  await invoke(page, "plugin_control", { sessionId, action: "escape" });
  await expect(settings).toBeVisible();
  await expect(page.locator("header input")).toBeFocused();
  await invoke(page, "plugin_control", { sessionId, action: "close" });
  await expect(settings).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(search).toBeVisible();
});

test("分离插件 ESC 最小化，恢复后保持分离状态和页面", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  const { sessionId } = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  await invoke(page, "plugin_control", { sessionId, action: "detach" });
  const label = `plugin-window-${sessionId}`;
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes(`sessionId=${sessionId}`));
      return !!shell;
    })
    .toBe(true);
  await expect(shell!.getByRole("button", { name: "取消分离", exact: true })).toBeVisible();
  // 外壳页先挂载 Header，宿主随后才显示窗口；真实交互从窗口可见后开始。
  await expect.poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label })).toBe(true);
  const content = native.browser
    .contexts()[0]!
    .pages()
    .find((candidate) => candidate.url().includes("com.sol.clipboard/dist/index.html"))!;
  // 启动器唤起后的三秒内 Escape 会返回搜索。这里验证超出该窗口后的系统最小化。
  await content.waitForTimeout(3100);
  await content.click("body");
  await expect.poll(() => content.evaluate(() => document.hasFocus())).toBe(true);
  await content.keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label }))
    .toBe(true);
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label }))
    .toBe(false);
  expect(await invoke(shell!, "plugin_session", { sessionId })).toMatchObject({
    presentation: "detached",
  });
  await expect.poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label })).toBe(true);
  await shell!.waitForTimeout(3100);
  await shell!.locator("header[data-tauri-drag-region]").click();
  await shell!.keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label }))
    .toBe(true);
});
