import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { DEFAULT_SETTINGS } from "@sol/core";
import { expect, invoke, nativeSettings, test } from "../support/native-host";

test.use({ preserveClipboard: true });

interface MainWindowRegion {
  clientWidth: number;
  clientHeight: number;
  /** GetWindowRgn 返回值：0 表示窗口没有区域裁剪。 */
  type: number;
  width: number;
  height: number;
}

/**
 * 插件面板曾把 12px 圆角窗口区域设置到共享的主窗口上；
 * 区域不会随窗口放大更新，主窗口会一直按插件页面尺寸裁剪设置内容。
 */
function mainWindowRegion(pid: number): MainWindowRegion {
  const script = fileURLToPath(new URL("../../fixtures/window-region.ps1", import.meta.url));
  const output = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", script, String(pid)],
    { windowsHide: true, encoding: "utf8", timeout: 30_000 },
  );
  return JSON.parse(output) as MainWindowRegion;
}

function expectMainWindowUnclipped(pid: number): void {
  const region = mainWindowRegion(pid);
  if (region.type === 0) return;
  expect(region.width, "主窗口区域不能窄于客户区，否则放大的页面会被裁掉").toBeGreaterThanOrEqual(
    region.clientWidth,
  );
  expect(region.height, "主窗口区域不能矮于客户区，否则放大的页面会被裁掉").toBeGreaterThanOrEqual(
    region.clientHeight,
  );
}

async function expectSettingsToFit(page: Page): Promise<void> {
  await expect(page.locator(".settings-panel")).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const label = window.__TAURI_INTERNALS__.metadata.currentWindow.label;
        const size = await window.__TAURI_INTERNALS__.invoke<{ width: number; height: number }>(
          "plugin:window|inner_size",
          { label },
        );
        const panel = document.querySelector<HTMLElement>(".settings-panel")!;
        const table = panel.querySelector("table")!;
        const viewport = table.closest<HTMLElement>('[data-slot="scroll-area-viewport"]')!;
        return Math.max(
          Math.abs(panel.getBoundingClientRect().right + 1 - size.width / devicePixelRatio),
          Math.abs(panel.getBoundingClientRect().bottom + 1 - size.height / devicePixelRatio),
          viewport.scrollWidth - viewport.clientWidth,
          table.getBoundingClientRect().right - viewport.getBoundingClientRect().right,
        );
      }),
    )
    .toBeLessThanOrEqual(1);

  for (const control of [
    page.getByRole("button", { name: "录制主唤起快捷键", exact: true }).first(),
    page.getByRole("button", { name: "添加快捷动作", exact: true }),
    page.getByRole("combobox", { name: "搜索应用、文件、目录或命令", exact: true }),
    page.getByRole("switch", { name: "启用", exact: true }),
    page.getByRole("button", { name: "移除快捷动作", exact: true }),
    page.getByRole("button", { name: "恢复默认快捷键", exact: true }),
  ]) {
    await control.scrollIntoViewIfNeeded();
    await expect(control).toBeInViewport({ ratio: 1 });
  }
}

test("内嵌插件返回只需配置停留秒数", async ({ page }) => {
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  const seconds = page.getByRole("spinbutton", { name: "内嵌插件停留时长（秒）" });
  await expect(seconds).toBeVisible({ timeout: 2500 });
  await expect(seconds).toHaveValue("30");
  await expect(page.getByRole("combobox", { name: "内嵌插件 Esc 行为" })).toHaveCount(0);
  await seconds.fill("45");
  await expect.poll(async () => (await nativeSettings(page)).value.pluginReturnSeconds).toBe(45);
});

test("快捷键设置在真实窗口打开、缩小和分离后完整显示", async ({ page, native }) => {
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        quickActions: [{ ...DEFAULT_SETTINGS.quickActions[0]!, accelerator: "Ctrl+Alt+Shift+F10" }],
      },
      expectedRevision: snapshot.revision,
    },
  });
  await invoke(page, "commands_run", { commandId: "sol:quick-center" });
  await expect(page.getByRole("button", { name: "添加快捷动作", exact: true })).toBeVisible();
  for (const size of [
    { width: 900, height: 620 },
    { width: 720, height: 500 },
    { width: 640, height: 480 },
  ]) {
    await invoke(page, "window_set_size", { ...size, search: false });
    await expectSettingsToFit(page);
    await page.screenshot({ path: test.info().outputPath(`shortcuts-${size.width}.png`) });
  }

  const detachedPage = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const settings = await detachedPage;
  await expect(settings.getByRole("button", { name: "取消分离", exact: true })).toBeVisible();
  await expect(settings.locator("[data-window-resize]")).toHaveCount(8);
  await expect(page.locator("[data-window-resize]")).toHaveCount(0);
  await expectSettingsToFit(settings);
  await settings.screenshot({ path: test.info().outputPath("shortcuts-detached.png") });
  await settings.getByRole("button", { name: "取消分离", exact: true }).click();
  await expectSettingsToFit(page);
});

test("设置返回后打开 SDK 演示插件，再返回设置时窗口与页面尺寸保持一致", async ({
  page,
  native,
}) => {
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        quickActions: [{ ...DEFAULT_SETTINGS.quickActions[0]!, accelerator: "Ctrl+Alt+Shift+F10" }],
      },
      expectedRevision: snapshot.revision,
    },
  });
  const exit = page.getByRole("button", { name: "返回上一页", exact: true });
  const search = page.getByRole("combobox", { name: "搜索应用", exact: true });
  for (let cycle = 0; cycle < 3; cycle++) {
    await invoke(page, "commands_run", { commandId: "sol:quick-center" });
    await expectSettingsToFit(page);
    await exit.click();
    await expect(search).toBeVisible();
    await invoke(page, "plugins_run", {
      request: { commandId: "com.sol.sdk-demo:demo" },
    });
    await expect(page.locator("header").filter({ hasText: "SDK 场景实验室" })).toBeVisible();
    await expect
      .poll(() =>
        native.browser
          .contexts()[0]!
          .pages()
          .some((candidate) => candidate.url().includes("com.sol.sdk-demo/dist/index.html")),
      )
      .toBe(true);
    await exit.click();
    await expect(search).toBeVisible();
    await invoke(page, "commands_run", { commandId: "sol:quick-center" });
    await expect(exit).toBeVisible();
    await page.waitForTimeout(1000); // 等待退出前的插件初始化和 resize 回调全部完成。
    await expect
      .poll(() =>
        page.evaluate(async () => {
          const label = "main";
          const [size, scale] = await Promise.all([
            window.__TAURI_INTERNALS__.invoke<{ width: number; height: number }>(
              "plugin:window|inner_size",
              { label },
            ),
            window.__TAURI_INTERNALS__.invoke<number>("plugin:window|scale_factor", { label }),
          ]);
          return {
            windowWidth: Math.round(size.width / scale),
            windowHeight: Math.round(size.height / scale),
          };
        }),
      )
      .toEqual({ windowWidth: 900, windowHeight: 620 });
    // WebView2 在非整数 DPI 下可能多报一两个视口像素，页面尺寸只要求与窗口接近。
    const layout = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
    expect(Math.abs(layout.width - 900)).toBeLessThanOrEqual(2);
    expect(Math.abs(layout.height - 620)).toBeLessThanOrEqual(2);
    expectMainWindowUnclipped(native.pid);
    await expectSettingsToFit(page);
  }
  await page.screenshot({ path: test.info().outputPath("settings-after-sdk-demo.png") });
});

test("SDK 演示返回设置后，连续调整窗口尺寸不会留下旧页面尺寸", async ({ page, native }) => {
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        quickActions: [{ ...DEFAULT_SETTINGS.quickActions[0]!, accelerator: "Ctrl+Alt+Shift+F10" }],
      },
      expectedRevision: snapshot.revision,
    },
  });
  await invoke(page, "commands_run", { commandId: "sol:quick-center" });
  await expectSettingsToFit(page);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  const session = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.sdk-demo:demo" },
  });
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" });
  await invoke(page, "commands_run", { commandId: "sol:quick-center" });
  await expectSettingsToFit(page);

  for (const size of [
    { width: 640, height: 480 },
    { width: 900, height: 620 },
  ]) {
    await page.evaluate(async (size) => {
      await Promise.all(
        Array.from({ length: 60 }, (_, index) =>
          window.__TAURI_INTERNALS__.invoke("window_set_size", {
            width: index % 2 ? 900 : 720,
            height: index % 2 ? 620 : 500,
            search: false,
          }),
        ),
      );
      await window.__TAURI_INTERNALS__.invoke("window_set_size", { ...size, search: false });
    }, size);
    expectMainWindowUnclipped(native.pid);
    await expectSettingsToFit(page);
  }
});
