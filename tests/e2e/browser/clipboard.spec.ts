import { test, expect, calls, emitHost } from "../support/browser-host";
import { searchInput, searchResults } from "../support/ui";

test("短文本粘贴到查询，长文本成为胶囊并可转换回输入", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.clipboard.text = "chrome";
  });
  await searchInput(page).press("Control+v");
  await expect(searchInput(page)).toHaveValue("chrome");
  await expect(
    searchResults(page).getByRole("option", { name: "Google Chrome" }).first(),
  ).toBeVisible();
  const text = "长文本内容".repeat(60);
  await page.evaluate((text) => {
    window.__SOL_E2E__.state.clipboard.text = text;
  }, text);
  await searchInput(page).press("Control+v");
  const capsule = page.getByRole("button", { name: "转换为输入内容", exact: true });
  await expect(capsule).toBeVisible();
  await capsule.click();
  await expect(searchInput(page)).toHaveValue(text);
  await expect(capsule).toHaveCount(0);
});

test("胶囊复制命令保留完整文本，Esc 移除胶囊", async ({ page }) => {
  const text = "第一行内容\n第二行内容".repeat(3);
  await page.evaluate((text) => {
    window.__SOL_E2E__.state.clipboard.text = text;
  }, text);
  await searchInput(page).press("Control+v");
  await expect(page.getByRole("button", { name: "移除该项", exact: true })).toBeVisible();
  await searchInput(page).press("Escape");
  await expect(page.getByRole("button", { name: "移除该项", exact: true })).toHaveCount(0);
  await searchInput(page).press("Control+v");
  await searchResults(page).getByRole("option", { name: "复制文本" }).first().click();
  await expect
    .poll(() => calls(page, "commands_run"))
    .toEqual([
      {
        command: "commands_run",
        args: { commandId: "sol:copy-text", query: text, title: "复制文本" },
      },
    ]);
});

test("文件粘贴生成路径胶囊，移除时释放授权", async ({ page }) => {
  await page.evaluate(() => {
    window.__SOL_E2E__.state.clipboard.files = ["C:\\Sol E2E\\项目计划.txt"];
    window.__SOL_E2E__.state.clipboard.fileTokens = ["test-path-token"];
    window.__SOL_E2E__.state.clipboard.fileKinds = ["file"];
  });
  await searchInput(page).press("Control+v");
  await expect(page.getByRole("button", { name: "转换为输入内容", exact: true })).toContainText(
    "项目计划.txt",
  );
  await page.getByRole("button", { name: "移除该项", exact: true }).click();
  await expect
    .poll(() => calls(page, "revoke_path_token"))
    .toEqual([{ command: "revoke_path_token", args: { token: "test-path-token" } }]);
});

test("剪贴板读取失败有通知，不覆盖已有查询", async ({ page }) => {
  await searchInput(page).fill("chrome");
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.clipboard_read = {
      code: "clipboard_unavailable",
      message: "测试剪贴板忙",
    };
  });
  await searchInput(page).press("Control+v");
  await expect
    .poll(async () => (await calls(page, "notify_error")).map((call) => call.args.message))
    .toContain("测试剪贴板忙");
  await expect(searchInput(page)).toHaveValue("chrome");
});

test("清理剪贴板事件移除胶囊并释放图片资产", async ({ page }) => {
  await page.evaluate(() => {
    Object.assign(window.__SOL_E2E__.state.clipboard, {
      imagePath: "C:\\Sol E2E\\image.png",
      imageThumbPath: "C:\\Sol E2E\\thumb.png",
      imageWidth: 120,
      imageHeight: 80,
    });
  });
  await searchInput(page).press("Control+v");
  await expect(page.getByRole("button", { name: "转换为输入内容", exact: true })).toContainText(
    "120×80",
  );
  await emitHost(page, "clipboard:cleared", 2);
  await expect(page.getByRole("button", { name: "移除该项", exact: true })).toHaveCount(0);
  await expect.poll(() => calls(page, "release_cached_asset")).toHaveLength(2);
});
