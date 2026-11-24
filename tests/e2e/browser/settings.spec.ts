import { test, expect, calls, savedSettings, emitHost } from "../support/browser-host";
import { openSettings, searchInput, searchResults, selectSetting, settingRow } from "../support/ui";

test.beforeEach(async ({ page }) => openSettings(page));

test("窗口默认顶部距离可搜索、自动保存并在刷新后保留", async ({ page }) => {
  await page.getByRole("textbox", { name: "搜索设置", exact: true }).fill("窗口默认顶部距离");
  const offset = page.getByRole("spinbutton", { name: "窗口默认顶部距离", exact: true });
  await expect(offset).toHaveValue("120");
  await offset.fill("200");
  await expect.poll(async () => (await savedSettings(page)).windowTop).toBe(200);
  await page.reload();
  await openSettings(page);
  await expect(offset).toHaveValue("200");
});

test("空格打开设置自动保存、刷新保留，开关控制执行与输入", async ({ page }) => {
  const toggle = () => settingRow(page, "空格键打开选中结果").getByRole("switch");
  await expect(toggle()).not.toBeChecked();
  await toggle().click();
  await expect.poll(async () => (await savedSettings(page)).spaceToOpen).toBe(true);
  await page.reload();
  await openSettings(page);
  await expect(toggle()).toBeChecked();
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await searchInput(page).fill("chrome");
  await expect(searchResults(page).getByRole("option", { selected: true })).toHaveCount(1);
  await searchInput(page).press("Space");
  await expect.poll(() => calls(page, "apps_launch")).toHaveLength(1);
  await expect(searchInput(page)).toHaveValue("");
  await openSettings(page);
  await toggle().click();
  await expect.poll(async () => (await savedSettings(page)).spaceToOpen).toBe(false);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await searchInput(page).fill("chrome");
  await expect(searchResults(page).getByRole("option", { selected: true })).toHaveCount(1);
  await searchInput(page).press("End");
  await searchInput(page).press("Space");
  await expect(searchInput(page)).toHaveValue("chrome ");
  expect(await calls(page, "apps_launch")).toHaveLength(1);
});

test("导航栏目和设置搜索正确联动，返回后保留搜索查询", async ({ page }) => {
  const nav = page.getByRole("navigation", { name: "设置", exact: true });
  await nav.getByRole("button", { name: "快捷键", exact: true }).click();
  await expect(page.getByRole("button", { name: "添加快捷动作" })).toBeVisible();
  await nav.getByRole("button", { name: "关于", exact: true }).click();
  await expect(page.getByRole("button", { name: "导出日志", exact: true })).toBeVisible();
  const filter = page.getByRole("textbox", { name: "搜索设置", exact: true });
  await filter.fill("主题");
  await expect(nav.getByRole("button", { name: "常规", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await expect(settingRow(page, "主题")).toBeVisible();
  await expect(settingRow(page, "失焦隐藏")).toBeHidden();
  await filter.fill("zzzz-no-setting");
  await expect(nav).toContainText("没有匹配的设置项");
  await filter.fill("");
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await searchInput(page).fill("chrome");
  await openSettings(page);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(searchInput(page)).toHaveValue("chrome");
});

test("主题自动保存且刷新后保留，语言切换更新整个界面", async ({ page }) => {
  await selectSetting(page, "主题", "深色");
  await expect(page.locator("html")).toHaveClass(/dark/);
  await expect.poll(async () => (await savedSettings(page)).theme).toBe("dark");
  await page.reload();
  await openSettings(page);
  await expect(settingRow(page, "主题").getByRole("combobox")).toContainText("深色");
  await selectSetting(page, "语言", "English");
  await expect(
    page
      .getByRole("navigation", { name: "Settings", exact: true })
      .getByRole("button", { name: "General", exact: true }),
  ).toBeVisible();
  await expect.poll(async () => (await savedSettings(page)).language).toBe("en-US");
  await selectSetting(page, "Language", "简体中文");
  await expect(page.getByRole("textbox", { name: "搜索设置", exact: true })).toBeVisible();
});

test("搜索提示和动画设置保存后立即生效", async ({ page }) => {
  await settingRow(page, "搜索提示文字").getByRole("textbox").fill("输入应用或文件");
  await settingRow(page, "界面动效").getByRole("switch").click();
  await expect.poll(async () => (await savedSettings(page)).placeholder).toBe("输入应用或文件");
  await expect(page.locator("html")).toHaveAttribute("data-animations", "on");
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(searchInput(page)).toHaveAttribute("placeholder", "输入应用或文件");
});

test("恢复默认有确认弹窗，取消不重置，确认仅重置常规设置", async ({ page }) => {
  await settingRow(page, "搜索提示文字").getByRole("textbox").fill("自定义提示");
  await expect.poll(async () => (await savedSettings(page)).placeholder).toBe("自定义提示");
  const reset = page.getByRole("button", { name: "恢复常规默认值", exact: true });
  await reset.click();
  await page.getByRole("button", { name: "取消", exact: true }).click();
  expect(await calls(page, "settings_reset")).toHaveLength(0);
  await reset.click();
  await page
    .getByRole("alertdialog")
    .getByRole("button", { name: "恢复默认", exact: true })
    .click();
  await expect.poll(async () => (await savedSettings(page)).placeholder).toBe("");
  expect((await savedSettings(page)).quickActions).toHaveLength(1);
});

test("添加和移除扫描目录会自动保存，选择重复目录不会新增", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.pickedDirectory = "C:\\Sol E2E\\Files";
  });
  const add = page.getByRole("button", { name: "添加扫描目录", exact: true });
  await add.click();
  await expect
    .poll(async () => (await savedSettings(page)).fileSearchDirectories)
    .toEqual(["C:\\Sol E2E\\Files"]);
  await add.click();
  await expect(page.getByRole("button", { name: "移除扫描目录", exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "移除扫描目录", exact: true }).click();
  await expect.poll(async () => (await savedSettings(page)).fileSearchDirectories).toEqual([]);
});

test("保存失败显示原因，后续编辑可以重试保存", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.settings_save = {
      code: "settings_io",
      message: "测试磁盘不可写",
    };
  });
  const input = settingRow(page, "搜索提示文字").getByRole("textbox");
  await input.fill("第一次修改");
  await expect(page.getByText("保存失败：测试磁盘不可写", { exact: true })).toBeVisible();
  expect((await savedSettings(page)).placeholder).toBe("");
  await input.fill("第二次修改");
  await expect.poll(async () => (await savedSettings(page)).placeholder).toBe("第二次修改");
  await expect(page.getByText("保存失败：测试磁盘不可写", { exact: true })).toHaveCount(0);
});

test("本地编辑遇到新 revision 时显示冲突，重新读取恢复宿主值", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.delays.settings_save = 500;
  });
  await settingRow(page, "搜索提示文字").getByRole("textbox").fill("本地草稿");
  await expect.poll(() => calls(page, "settings_save")).toHaveLength(1);
  const snapshot = await page.evaluate(() => {
    const state = window.__SOL_E2E__.state;
    state.settings = {
      ...state.settings,
      revision: state.settings.revision + 1,
      value: { ...state.settings.value, placeholder: "其他窗口的值" },
    };
    return state.settings;
  });
  await emitHost(page, "settings:changed", snapshot);
  await expect(
    page.getByText("设置已在其他窗口更新，请重新读取后再保存", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "重新读取", exact: true }).click();
  await expect(settingRow(page, "搜索提示文字").getByRole("textbox")).toHaveValue("其他窗口的值");
});

test("关于页面显示宿主信息并支持导出诊断和失败反馈", async ({ page }) => {
  await page
    .getByRole("navigation", { name: "设置", exact: true })
    .getByRole("button", { name: "关于", exact: true })
    .click();
  await expect(page.getByText("0.1.0", { exact: true })).toBeVisible();
  await expect(page.getByText("42 ms", { exact: true })).toBeVisible();
  const exportButton = page.getByRole("button", { name: "导出日志", exact: true });
  await exportButton.click();
  await expect(
    page.getByText("已导出到 C:\\Sol E2E\\diagnostics.zip", { exact: true }),
  ).toBeVisible();
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.diagnostics_export = {
      code: "diagnostics_failed",
      message: "测试导出失败",
    };
  });
  await exportButton.click();
  await expect(page.getByText("日志导出失败：测试导出失败", { exact: true })).toBeVisible();
});
