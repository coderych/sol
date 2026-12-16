import { DEFAULT_SETTINGS } from "@sol/core";
import { test, expect, apps, calls, emitHost } from "../support/browser-host";
import { searchInput, searchResults } from "../support/ui";

test("启动后聚焦搜索框，空输入显示最近使用空态", async ({ page }) => {
  await expect(searchInput(page)).toHaveValue("");
  await expect(searchResults(page)).toContainText("暂无最近使用");
  await expect(searchResults(page).getByRole("option")).toHaveCount(0);
});

for (const { query, title } of [
  { query: "chrome", title: "Google Chrome" },
  { query: "  CHROME  ", title: "Google Chrome" },
  { query: "vscode", title: "Visual Studio Code" },
  { query: "weixin", title: "微信" },
  { query: "项目计划", title: "项目计划.txt" },
  { query: "项目资料", title: "项目资料" },
]) {
  test(`搜索 ${query} 返回 ${title}`, async ({ page }) => {
    await searchInput(page).fill(query);
    await expect(searchResults(page).getByRole("option", { name: title }).first()).toBeVisible();
  });
}

test("关闭内置命令后无匹配显示空态，Esc 清空查询，再次 Esc 隐藏窗口", async ({ page }) => {
  await page.evaluate(() => {
    const state = window.__SOL_E2E__.state;
    state.settings = {
      ...state.settings,
      value: { ...state.settings.value, showHostCommands: false },
    };
    window.__SOL_E2E__.emit("settings:changed", state.settings);
  });
  await searchInput(page).fill("zzzz-no-such-sol-target");
  await expect(searchResults(page)).toContainText("未找到匹配结果");
  await searchInput(page).press("Escape");
  await expect(searchInput(page)).toHaveValue("");
  await expect(searchResults(page)).toContainText("暂无最近使用");
  await expect.poll(() => calls(page, "window_escape")).toHaveLength(0);
  await searchInput(page).press("Escape");
  await expect.poll(() => page.evaluate(() => window.__SOL_E2E__.state.visible)).toBe(false);
});

test.describe("列表模式", () => {
  test.use({
    settings: {
      ...DEFAULT_SETTINGS,
      displayMode: "list",
      animationsEnabled: false,
      autoPasteSeconds: 0,
    },
  });

  test("方向键更新选中项，Enter 启动选中应用并清空查询", async ({ page }) => {
    await searchInput(page).fill("chrome");
    const options = searchResults(page).getByRole("option");
    await expect(options).toHaveCount(3);
    await expect(options.nth(0)).toHaveAttribute("aria-selected", "true");
    await searchInput(page).press("ArrowDown");
    await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
    await expect(searchInput(page)).toHaveAttribute("aria-activedescendant", "sol-result-1");
    await searchInput(page).press("ArrowUp");
    await expect(options.nth(0)).toHaveAttribute("aria-selected", "true");
    const title = await options.nth(0).getAttribute("title");
    await searchInput(page).press("Enter");
    await expect
      .poll(() => calls(page, "apps_launch"))
      .toEqual([
        { command: "apps_launch", args: { id: apps.find((app) => app.target === title)!.id } },
      ]);
    await expect(searchInput(page)).toHaveValue("");
    await expect.poll(() => calls(page, "window_hide")).toHaveLength(1);
  });

  test("Alt+2 执行第二个结果", async ({ page }) => {
    await searchInput(page).fill("chrome");
    const options = searchResults(page).getByRole("option");
    await expect(options).toHaveCount(3);
    const target = await options.nth(1).getAttribute("title");
    await searchInput(page).press("Alt+2");
    await expect
      .poll(() => calls(page, "apps_launch"))
      .toEqual([
        { command: "apps_launch", args: { id: apps.find((app) => app.target === target)!.id } },
      ]);
  });
});

test("聚合模式显示分组，左右键移动卡片选择", async ({ page }) => {
  await searchInput(page).fill("chrome");
  const group = searchResults(page).getByRole("group", { name: "应用", exact: true });
  await expect(group.getByRole("option")).toHaveCount(2);
  await expect(searchResults(page).getByRole("option", { selected: true })).toHaveCount(1);
  const before = await searchInput(page).getAttribute("aria-activedescendant");
  await searchInput(page).press("ArrowRight");
  await expect(searchInput(page)).not.toHaveAttribute("aria-activedescendant", before!);
  await searchInput(page).press("ArrowLeft");
  await expect(searchInput(page)).toHaveAttribute("aria-activedescendant", before!);
});

test("点击文件和目录走宿主文件打开接口", async ({ page }) => {
  await searchInput(page).fill("项目计划");
  await searchResults(page).getByRole("option", { name: "项目计划.txt" }).first().click();
  await expect
    .poll(() => calls(page, "files_open"))
    .toEqual([{ command: "files_open", args: { path: "C:\\Sol E2E\\项目计划.txt" } }]);
  await searchInput(page).fill("项目资料");
  await searchResults(page).getByRole("option", { name: "项目资料" }).first().click();
  await expect.poll(() => calls(page, "files_open")).toHaveLength(2);
});

test("快捷中心命令进入快捷键设置栏目", async ({ page }) => {
  await searchInput(page).fill("快捷中心");
  await searchResults(page).getByRole("option", { name: "快捷中心" }).first().click();
  await expect(
    page
      .getByRole("navigation", { name: "设置", exact: true })
      .getByRole("button", { name: "快捷键", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("button", { name: "添加快捷动作" })).toBeVisible();
});

test("Tab 补全命令名称，输入组合期间 Enter 不执行结果", async ({ page }) => {
  await searchInput(page).fill("重建应用索");
  await searchInput(page).press("Tab");
  await expect(searchInput(page)).toHaveValue("重建应用索引");
  await expect(searchResults(page).getByRole("option").first()).toBeVisible();
  await searchInput(page).dispatchEvent("compositionstart");
  await searchInput(page).press("Enter");
  expect(await calls(page, "commands_run")).toHaveLength(0);
  await searchInput(page).dispatchEvent("compositionend");
  await searchInput(page).press("Enter");
  await expect.poll(() => calls(page, "commands_run")).toHaveLength(1);
});

test("快速输入只发布最后一次查询的结果", async ({ page }) => {
  await searchInput(page).fill("chrome");
  await searchInput(page).fill("weixin");
  await searchInput(page).fill("项目计划");
  await expect(
    searchResults(page).getByRole("option", { name: "项目计划.txt" }).first(),
  ).toBeVisible();
  await expect(searchResults(page).getByRole("option", { name: "Google Chrome" })).toHaveCount(0);
  await expect(searchInput(page)).toHaveValue("项目计划");
});

test("搜索失败可重试，启动失败保留输入并通知用户", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.search_candidates = {
      code: "index_io",
      message: "测试索引不可用",
    };
  });
  await emitHost(page, "window:shown");
  await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(searchResults(page)).toContainText("暂无最近使用");
  await searchInput(page).fill("chrome");
  const result = searchResults(page).getByRole("option", { name: "Google Chrome" }).first();
  await expect(result).toBeVisible();
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.apps_launch = {
      code: "app_launch_failed",
      message: "测试启动失败",
    };
  });
  await result.click();
  await expect
    .poll(async () => (await calls(page, "notify_error")).map((call) => call.args.message))
    .toContain("启动失败：测试启动失败");
  await expect(searchInput(page)).toHaveValue("chrome");
  expect(await calls(page, "window_hide")).toHaveLength(0);
});

test("宿主快捷搜索事件替换查询并恢复输入焦点", async ({ page }) => {
  await emitHost(page, "quick:search", "chrome");
  await expect(searchInput(page)).toHaveValue("chrome");
  await expect(searchInput(page)).toBeFocused();
  await expect(
    searchResults(page).getByRole("option", { name: "Google Chrome" }).first(),
  ).toBeVisible();
});

test("完整 URL 提供打开链接命令并保留原地址", async ({ page }) => {
  const url = "https://example.com/sol-e2e?q=chrome";
  await searchInput(page).fill(`  ${url}  `);
  const open = searchResults(page).getByRole("option", { name: "打开链接" }).first();
  await expect(open).toBeVisible();
  await open.click();
  await expect
    .poll(() => calls(page, "commands_run"))
    .toEqual([
      {
        command: "commands_run",
        args: { commandId: "sol:open-url", query: url, title: "打开链接" },
      },
    ]);
});

test("执行命令后按设置清空查询", async ({ page }) => {
  await searchInput(page).fill("https://example.com/sol-e2e");
  await searchResults(page).getByRole("option", { name: "打开链接" }).first().click();
  await expect.poll(() => calls(page, "commands_run")).toHaveLength(1);
  await expect.poll(() => calls(page, "window_hide")).toHaveLength(1);
  await emitHost(page, "window:shown");
  await expect(searchInput(page)).toHaveValue("");
});

test("关闭执行后清空时保留查询", async ({ page }) => {
  await page.evaluate(() => {
    const state = window.__SOL_E2E__.state;
    state.settings = {
      ...state.settings,
      revision: state.settings.revision + 1,
      value: { ...state.settings.value, clearQueryAfterLaunch: false },
    };
    window.__SOL_E2E__.emit("settings:changed", state.settings);
  });
  await searchInput(page).fill("https://example.com/sol-e2e");
  await searchResults(page).getByRole("option", { name: "打开链接" }).first().click();
  await expect.poll(() => calls(page, "commands_run")).toHaveLength(1);
  await expect.poll(() => calls(page, "window_hide")).toHaveLength(1);
  await emitHost(page, "window:shown");
  await expect(searchInput(page)).toHaveValue("https://example.com/sol-e2e");
});

test("内容操作不参与关键词搜索和 Tab 补全", async ({ page }) => {
  for (const query of ["打开文件", "打开链接", "open url", "复制路径", "定位文件"]) {
    await searchInput(page).fill(query);
    await expect(
      searchResults(page).getByRole("option", { name: "复制文本" }).first(),
    ).toBeVisible();
    for (const name of ["打开文件", "打开文件夹", "打开文件或目录", "打开链接", "复制路径"]) {
      await expect(searchResults(page).getByRole("option", { name, exact: true })).toHaveCount(0);
    }
  }
  await searchInput(page).fill("打开文");
  await searchInput(page).press("Tab");
  await expect(searchInput(page)).toHaveValue("打开文");
  expect(await calls(page, "commands_run")).toHaveLength(0);
});

test("数字、版本和 IP 查询禁用 Alt 数字快选", async ({ page }) => {
  for (const query of ["123", "1.2.3", "192.168.1.1", "2001:db8::1"]) {
    await searchInput(page).fill(query);
    await expect(
      searchResults(page).getByRole("option", { name: "复制文本" }).first(),
    ).toBeVisible();
    await searchInput(page).press("Alt+1");
    expect(await calls(page, "commands_run")).toHaveLength(0);
    expect(await calls(page, "apps_launch")).toHaveLength(0);
    await expect(searchInput(page)).toHaveValue(query);
  }
});

test("聚合卡片中的应用与命令图标保持同一水平线", async ({ page }) => {
  await page.addInitScript(() => {
    const state = window.__SOL_E2E__.state;
    const now = Date.now();
    state.usage = [
      {
        key: "app:C:\\Sol E2E\\微信.exe\u0000",
        kind: "app" as const,
        title: "微信",
        target: "C:\\Sol E2E\\微信.exe",
        useCount: 3,
        lastUsedAt: now,
      },
      {
        key: "command:sol:settings",
        kind: "command" as const,
        title: "设置",
        target: "sol:settings",
        useCount: 2,
        lastUsedAt: now - 1000,
      },
    ];
    state.pins = [
      {
        key: "app:C:\\Sol E2E\\微信.exe\u0000",
        kind: "app",
        title: "微信",
        target: "C:\\Sol E2E\\微信.exe",
        args: "",
      },
      {
        key: "command:sol:settings",
        kind: "command",
        title: "设置",
        target: "sol:settings",
        args: "",
      },
    ];
  });
  await page.reload();
  await expect(searchInput(page)).toBeFocused();
  await expect(searchResults(page).getByRole("option").first()).toBeVisible();

  const iconTops = (group: string) =>
    page.evaluate((name) => {
      const section = document.querySelector(`section[aria-label="${name}"]`)!;
      return Array.from(section.querySelectorAll(".sol-entity-icon")).map(
        (icon) => icon.getBoundingClientRect().top,
      );
    }, group);

  for (const group of ["最近使用", "固定"]) {
    const tops = await iconTops(group);
    expect(tops.length).toBeGreaterThan(1);
    expect(Math.max(...tops) - Math.min(...tops)).toBeLessThanOrEqual(0.5);
  }
});
