import { test, expect, apps, calls, savedSettings } from "../support/browser-host";
import { openSettings } from "../support/ui";

test.beforeEach(async ({ page }) => {
  await openSettings(page);
  await page
    .getByRole("navigation", { name: "设置", exact: true })
    .getByRole("button", { name: "快捷键", exact: true })
    .click();
});

test("录制主快捷键暂停宿主快捷键，提交后保存并恢复", async ({ page }) => {
  const record = page.getByRole("button", { name: "录制主唤起快捷键", exact: true }).first();
  await record.click();
  await expect
    .poll(async () =>
      (await calls(page, "hotkey_set_recording")).some((call) => call.args.active === true),
    )
    .toBe(true);
  await record.press("Control+Shift+K");
  await expect.poll(async () => (await savedSettings(page)).hotkey).toBe("Ctrl+Shift+K");
  await expect(record).toContainText("Ctrl+Shift+K");
  await expect
    .poll(async () => (await calls(page, "hotkey_set_recording")).at(-1)?.args.active)
    .toBe(false);
});

test("Esc 取消录制，不修改快捷键", async ({ page }) => {
  const record = page.getByRole("button", { name: "录制主唤起快捷键", exact: true }).first();
  await record.click();
  await expect
    .poll(async () =>
      (await calls(page, "hotkey_set_recording")).some((call) => call.args.active === true),
    )
    .toBe(true);
  await record.press("Escape");
  await expect(record).toContainText("Shift+Space");
  expect(await calls(page, "settings_save")).toHaveLength(0);
  await expect
    .poll(async () => (await calls(page, "hotkey_set_recording")).at(-1)?.args.active)
    .toBe(false);
});

test("新增快捷动作可搜索应用目标、禁用并删除", async ({ page }) => {
  await page.getByRole("button", { name: "添加快捷动作", exact: true }).click();
  await expect.poll(async () => (await savedSettings(page)).quickActions.length).toBe(2);
  const target = page
    .getByRole("combobox", { name: "搜索应用、文件、目录或命令", exact: true })
    .last();
  await target.fill("chrome");
  await expect(page.getByRole("listbox").getByRole("option")).toHaveCount(2);
  await page
    .getByRole("listbox")
    .getByRole("option", { name: /Google Chrome/ })
    .click();
  await expect
    .poll(async () => (await savedSettings(page)).quickActions.at(-1)?.target)
    .toBe(apps[0]!.id);
  await page.getByRole("switch", { name: "启用", exact: true }).last().click();
  await expect
    .poll(async () => (await savedSettings(page)).quickActions.at(-1)?.enabled)
    .toBe(false);
  await page.getByRole("button", { name: "移除快捷动作", exact: true }).last().click();
  await expect.poll(async () => (await savedSettings(page)).quickActions.length).toBe(1);
});

test("宿主拒绝冲突快捷键时回退原值并显示原因", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.settings_save = {
      code: "hotkey_conflict",
      message: "测试组合键被占用",
    };
  });
  const record = page.getByRole("button", { name: "录制主唤起快捷键", exact: true }).first();
  await record.click();
  await expect
    .poll(async () =>
      (await calls(page, "hotkey_set_recording")).some((call) => call.args.active === true),
    )
    .toBe(true);
  await record.press("Control+Shift+K");
  await expect(page.getByText("快捷键不可用：测试组合键被占用", { exact: true })).toBeVisible();
  await expect(record).toContainText("Shift+Space");
  expect((await savedSettings(page)).hotkey).toBe("Shift+Space");
});
