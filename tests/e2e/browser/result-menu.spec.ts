import { test, expect, calls, apps, emitHost } from "../support/browser-host";
import { searchInput, searchResults } from "../support/ui";

test.beforeEach(async ({ page }) => {
  await searchInput(page).fill("chrome");
  await expect(
    searchResults(page).getByRole("option", { name: "Google Chrome" }).first(),
  ).toBeVisible();
});

test("结果菜单复制路径、显示位置并可用 Esc 关闭", async ({ page }) => {
  const result = searchResults(page).getByRole("option", { name: "Google Chrome" }).first();
  await result.click({ button: "right" });
  await page.getByRole("menuitem", { name: "复制路径", exact: true }).click();
  await expect
    .poll(() => calls(page, "clipboard_write_text"))
    .toEqual([{ command: "clipboard_write_text", args: { text: apps[0]!.target } }]);
  await expect(page.getByRole("menu")).toHaveCount(0);
  await result.click({ button: "right" });
  await page.getByRole("menuitem", { name: "在文件管理器中显示", exact: true }).click();
  await expect.poll(() => calls(page, "reveal_target")).toHaveLength(1);
  await result.click({ button: "right" });
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(searchInput(page)).toHaveValue("chrome");
});

test("固定应用在清空查询后保留，可取消固定", async ({ page }) => {
  await searchResults(page)
    .getByRole("option", { name: "Google Chrome" })
    .first()
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "固定到搜索框", exact: true }).click();
  await expect.poll(() => calls(page, "pinned_set")).toHaveLength(1);
  await searchInput(page).press("Escape");
  const pinned = searchResults(page).getByRole("group", { name: "固定", exact: true });
  await expect(pinned.getByRole("option", { name: "Google Chrome" })).toBeVisible();
  await pinned.getByRole("option").click({ button: "right" });
  await page.getByRole("menuitem", { name: "从固定分组移除", exact: true }).click();
  await expect(pinned).toHaveCount(0);
  await expect.poll(() => calls(page, "pinned_set")).toHaveLength(2);
});

test("最近使用记录可以从菜单删除", async ({ page }) => {
  await page.evaluate((app) => {
    window.__SOL_E2E__.state.usage = [
      {
        key: "app:chrome",
        kind: "app",
        title: app.name,
        target: app.target,
        useCount: 3,
        lastUsedAt: Date.now(),
      },
    ];
  }, apps[0]!);
  await searchInput(page).press("Escape");
  await emitHost(page, "window:shown");
  const recent = searchResults(page).getByRole("group", { name: "最近使用", exact: true });
  await expect(recent.getByRole("option")).toHaveCount(1);
  await recent.getByRole("option").click({ button: "right" });
  await page.getByRole("menuitem", { name: "从使用记录删除", exact: true }).click();
  await expect(searchResults(page)).toContainText("暂无最近使用");
  await expect
    .poll(() => calls(page, "usage_remove"))
    .toEqual([{ command: "usage_remove", args: { key: "app:chrome" } }]);
});

test("聚合分组可展开、收起", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.apps = Array.from({ length: 12 }, (_, index) => ({
      id: `tool-${index}`,
      name: `Tool ${index}`,
      target: `C:\\Sol E2E\\tool-${index}.exe`,
      args: "",
      workingDir: null,
      iconTarget: null,
      source: "start-menu",
    }));
  });
  await searchInput(page).fill("tool");
  const group = searchResults(page).getByRole("group", { name: "应用", exact: true });
  await expect(group.getByRole("option")).toHaveCount(8);
  const section = group.locator("..");
  await section.getByRole("button", { name: "展开", exact: true }).click();
  await expect(group.getByRole("option")).toHaveCount(12);
  await section.getByRole("button", { name: "收起", exact: true }).click();
  await expect(group.getByRole("option")).toHaveCount(8);
});
