import type { Page } from "@playwright/test";
import type { WorkspaceStatus } from "../../../apps/desktop/src/lib/workspace";
import { calls, emitHost, expect, test } from "../support/browser-host";
import { openSettings } from "../support/ui";

const member = {
  configured: true,
  account: { id: "preview", email: "lin@example.test" },
  enabled: false,
  auto: true,
  scopes: ["preferences", "installations", "options", "entries"],
  clipboardFiles: false,
  running: false,
  lastSyncAt: null,
  pending: false,
  pendingAreas: [],
  issues: [],
  issueCount: 0,
  error: null,
} satisfies WorkspaceStatus;

test.beforeEach(async ({ page }) => openSettings(page));

async function authenticateWith(page: Page, status: WorkspaceStatus) {
  await page.evaluate((account) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async <T>(
      command: string,
      args?: Record<string, unknown>,
    ) => {
      if (command !== "workspace_authenticate") return invoke<T>(command, args);
      window.__SOL_E2E__.emit("workspace:status", account);
      return account as T;
    };
  }, status);
}

test("登录成功才打开同步页，重新登录弹窗关闭后焦点回到页内入口", async ({ page }) => {
  await page.getByRole("navigation").getByRole("button", { name: "关于" }).click();
  await page.getByRole("button", { name: "登录", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await authenticateWith(page, member);
  await dialog.getByRole("button", { name: "使用 GitHub 登录" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("heading", { name: member.account.email })).toBeFocused();
  await expect(page.getByRole("switch", { name: "剪贴板历史" })).not.toBeChecked();
  expect(await calls(page, "workspace_update")).toHaveLength(0);
  expect(await calls(page, "workspace_run")).toHaveLength(0);

  await emitHost(page, "workspace:status", { ...member, account: null, scopes: [] });
  await expect(page.getByRole("heading", { name: "已退出登录" })).toBeVisible();
  const relogin = page.getByRole("button", { name: "重新登录" });
  await relogin.click();
  await expect(dialog.getByRole("button", { name: "使用 GitHub 登录" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(relogin).toBeFocused();
});

test("GitHub 登录后可直接使用当前设备的同步设置", async ({ page }) => {
  await authenticateWith(page, member);
  await page.getByRole("button", { name: "登录", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "使用 GitHub 登录" }).click();
  await expect(dialog).toHaveCount(0);
  const identity = page.getByRole("heading", { name: member.account.email });
  await expect(identity).toBeFocused();
  await expect(
    page.getByRole("button", { name: /lin@example.test/ }).getByRole("img", { name: "手动同步" }),
  ).toBeVisible();
  await expect(page.getByRole("switch", { name: "自动同步" })).not.toBeChecked();
  await expect(page.getByRole("radio")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "立即同步" })).toBeEnabled();
  await expect(page.getByRole("switch", { name: "剪贴板历史" })).not.toBeChecked();
  await expect(page.getByLabel("显示名称")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "退出登录" })).toBeEnabled();
  expect(await calls(page, "workspace_update")).toHaveLength(0);
  expect(await calls(page, "workspace_run")).toHaveLength(0);
});

test("同步范围、云端数据、设备操作及冲突比较适配宽窄窗口", async ({ page }) => {
  await page.evaluate(() => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async <T>(
      command: string,
      args?: Record<string, unknown>,
    ) => {
      if (command === "plugin:window|inner_size") {
        return {
          width: window.innerWidth * devicePixelRatio,
          height: window.innerHeight * devicePixelRatio,
        } as T;
      }
      return invoke<T>(command, args);
    };
  });
  await page.setViewportSize({ width: 1000, height: 930 });
  await expect(page.locator("html")).toHaveCSS("width", "1000px");
  const issue = {
    scope: "global",
    area: "preferences",
    key: ["theme"],
    revision: 3,
    deviceStamp: "seen",
    kind: "conflict",
    deviceSummary: "dark",
    cloudSummary: "light",
    hasPackage: false,
  } as const;
  const status = {
    ...member,
    enabled: true,
    lastSyncAt: Date.UTC(2026, 10, 28, 2, 30),
    issues: [{ ...issue, key: [...issue.key] }],
    issueCount: 1,
  } satisfies WorkspaceStatus;
  await expect(page.getByRole("button", { name: "登录", exact: true })).toBeEnabled();
  await emitHost(page, "workspace:status", status);
  await page.getByRole("button", { name: new RegExp(member.account.email) }).click();
  const scope = page.getByRole("region", { name: "同步", exact: true });
  const quota = page.getByRole("region", { name: "用量与配额" });
  const devices = page.getByRole("region", { name: "设备", exact: true });
  const info = quota.getByRole("button", { name: "查看用量明细与限制" });
  await expect(quota).toContainText("208.5 MiB / 1 GiB");
  await expect(quota.getByRole("progressbar", { name: "总占用" })).toBeVisible();
  await info.focus();
  const tip = page.getByRole("tooltip");
  for (const text of [
    "24 KiB",
    "12 MiB",
    "512 KiB",
    "196 MiB",
    "9 条",
    "24 条",
    "1 MiB",
    "128 MiB",
  ])
    await expect(tip).toContainText(text);
  await page.keyboard.press("Escape");
  await expect(tip).toHaveCount(0);
  await scope.getByRole("button", { name: "查看同步范围说明" }).focus();
  await expect(tip).toContainText("仅保存在当前设备");
  await page.keyboard.press("Escape");
  await expect(tip).toHaveCount(0);
  await expect(devices.getByRole("listitem")).toHaveCount(2);
  await expect(devices.getByRole("listitem").first()).toContainText("本机");
  await expect(devices.getByRole("listitem").last()).toContainText("导入配置");
  const sections = async () => (await calls(page, "workspace_overview")).map((call) => call.args);
  const sectionArgs = (section: string) => ({ accountId: member.account.id, section });
  expect(await sections()).toEqual([sectionArgs("usage"), sectionArgs("devices")]);
  await devices.getByRole("button", { name: "刷新设备", exact: true }).click();
  expect(await sections()).toEqual(["usage", "devices", "devices"].map(sectionArgs));
  await quota.getByRole("button", { name: "刷新用量", exact: true }).click();
  expect(await sections()).toEqual(["usage", "devices", "devices", "usage"].map(sectionArgs));
  expect(await calls(page, "workspace_run")).toHaveLength(0);
  await expect(scope.getByRole("switch", { name: "自动同步", exact: true })).toBeChecked();
  const clipboard = scope.getByRole("switch", { name: "剪贴板历史" });
  const clipboardFiles = scope.getByRole("switch", { name: "剪贴板文件" });
  await expect(scope.getByRole("list", { name: "同步范围" }).getByRole("switch")).toHaveCount(6);
  for (const name of ["应用设置", "插件安装包", "插件设置", "插件数据"])
    await expect(scope.getByRole("switch", { name })).toBeChecked();
  await expect(clipboard).not.toBeChecked();
  await expect(clipboardFiles).toBeDisabled();
  await expect(clipboard).toHaveAccessibleDescription(/不提供端到端加密/);
  const local = page.getByText("dark", { exact: true });
  const cloud = page.getByText("light", { exact: true });
  expect((await cloud.boundingBox())!.x).toBeGreaterThan((await local.boundingBox())!.x);

  await page.setViewportSize({ width: 620, height: 760 });
  await expect(page.locator("html")).toHaveCSS("width", "620px");
  await expect(clipboard).toBeVisible();
  expect((await cloud.boundingBox())!.y).toBeGreaterThan((await local.boundingBox())!.y);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(620);
});

test("离开后回到同步页保留已读取的云端数据", async ({ page }) => {
  await emitHost(page, "workspace:status", { ...member, enabled: true });
  const account = page.getByRole("button", { name: new RegExp(member.account.email) });
  await account.click();
  const quota = page.getByRole("region", { name: "用量与配额", exact: true });
  const devices = page.getByRole("region", { name: "设备", exact: true });
  await expect(quota).toContainText("208.5 MiB / 1 GiB");
  await expect(devices.getByText("MacBook Air")).toBeVisible();
  const before = (await calls(page, "workspace_overview")).length;

  await page.getByRole("navigation").getByRole("button", { name: "关于" }).click();
  await expect(quota).toHaveCount(0);
  await account.click();
  await expect(quota).toContainText("208.5 MiB / 1 GiB");
  await expect(devices.getByText("MacBook Air")).toBeVisible();
  expect(await calls(page, "workspace_overview")).toHaveLength(before);
});
