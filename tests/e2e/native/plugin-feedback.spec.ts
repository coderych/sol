import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginSummary } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";
import { nativeMenuAction } from "../support/native-menu";
import { headerMenu, headerMenus } from "../support/header-menu";
import { openSettings, searchInput, searchResults } from "../support/ui";
import { checkWindowFrame } from "../support/window-frame";

const execute = promisify(execFile);
const demoId = "com.sol.sdk-demo";
const pages = (native: NativeSession) => native.browser.contexts()[0]!.pages();
test("实际整窗合成保留完整边框、自定义圆角且无阴影", async ({ page, native }) => {
  const session = await open(page, native);
  const checkFrame = async (shell: Page, name: string, nativeRegion: boolean) => {
    await session.content.getByLabel("演示文字", { exact: true }).click();
    const windows = await checkWindowFrame(
      shell,
      native.pid,
      name,
      "section > [aria-hidden='true']",
    );
    const window = windows.find((candidate: { width: number }) => candidate.width > 100)!;
    // 内嵌插件的圆角由页面绘制：共享主窗口不能保留原生窗口区域。
    // 独立插件外壳才使用原生圆角区域。
    expect(window.kind, `${name}: 窗口区域`).toBe(nativeRegion ? 3 : 0);
    if (nativeRegion) {
      expect(window).toMatchObject({
        corner: false,
        bottomLeft: false,
        bottomRight: false,
        center: true,
        nonClientRendering: 0,
      });
    }
  };
  await checkFrame(page, "embedded-frame", false);
  await invoke(page, "window_set_size", { width: 801, height: 521, search: false });
  await expect
    .poll(() =>
      page
        .locator("section")
        .first()
        .evaluate((element) => Math.round(element.getBoundingClientRect().width)),
    )
    .toBe(801);
  await checkFrame(page, "resized-frame", false);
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
  await expect(shell!.locator("[data-window-resize]")).toHaveCount(8);
  await expect(page.locator("[data-window-resize]")).toHaveCount(0);
  await checkFrame(shell!, "detached-frame", true);
  const settings = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: { value: { ...settings.value, theme: "dark" }, expectedRevision: settings.revision },
  });
  await expect(session.content.locator("html")).toHaveClass("dark");
  await checkFrame(shell!, "dark-frame", true);
});

test("搜索与设置整窗边框在收起、展开及分离后完整", async ({ page, native }) => {
  for (const theme of ["light", "dark"] as const) {
    const settings = await nativeSettings(page);
    await invoke(page, "settings_save", {
      request: {
        value: { ...settings.value, theme, showRecent: false },
        expectedRevision: settings.revision,
      },
    });
    await searchInput(page).fill("");
    await expect(page.locator(".sol-search-surface")).toHaveAttribute("data-expanded", "false");
    await searchInput(page).click();
    await checkWindowFrame(page, native.pid, `${theme}-collapsed-search`, ".sol-search-surface");
    await searchInput(page).fill("Sol E2E Probe");
    await expect(
      searchResults(page).getByRole("option", { name: "Sol E2E Probe" }).first(),
    ).toBeVisible();
    await checkWindowFrame(page, native.pid, `${theme}-expanded-search`, ".sol-search-surface");
    await openSettings(page);
    await page.locator("header:visible").click();
    await checkWindowFrame(page, native.pid, `${theme}-settings`, ".settings-panel");
    await page.getByRole("button", { name: "分离窗口", exact: true }).click();
    let detached: Page | undefined;
    await expect
      .poll(() => {
        detached = pages(native).find((candidate) => candidate.url().includes("detached=1"));
        return !!detached;
      })
      .toBe(true);
    await expect(detached!.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
    await detached!.locator("header").click();
    await checkWindowFrame(detached!, native.pid, `${theme}-detached-settings`, ".settings-panel");
    await detached!.getByRole("button", { name: "取消分离", exact: true }).click();
    await expect(page.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "返回上一页", exact: true }).click();
    await expect(searchInput(page)).toBeVisible();
  }
});
async function open(page: Page, native: NativeSession) {
  const session = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${demoId}:demo` },
  });
  let content: Page | undefined;
  await expect
    .poll(() => {
      content = pages(native).find((candidate) =>
        candidate.url().includes(`${demoId}/dist/index.html`),
      );
      return !!content;
    })
    .toBe(true);
  await expect(content!.getByRole("heading", { name: "SDK 能力演示", exact: true })).toBeVisible();
  return { ...session, content: content! };
}

test("Demo 左右栏独立滚动，分离后位置保留且不出现原生滚动条", async ({ page, native }) => {
  const session = await open(page, native);
  const viewport = session.content
    .getByTestId("demo-controls")
    .locator(':scope > [data-slot="scroll-area-viewport"]');
  await expect.poll(() => viewport.evaluate((element) => element.clientHeight)).toBeLessThan(400);
  await viewport.hover();
  await session.content.mouse.wheel(0, 600);
  await expect.poll(() => viewport.evaluate((element) => element.scrollTop)).toBeGreaterThan(100);
  const result = session.content
    .getByTestId("demo-results")
    .locator(':scope > [data-slot="scroll-area-viewport"]');
  expect(await result.evaluate((element) => element.scrollTop)).toBe(0);
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "detach" });
  await expect
    .poll(() =>
      pages(native).some((candidate) => candidate.url().includes(`sessionId=${session.sessionId}`)),
    )
    .toBe(true);
  expect(await viewport.evaluate((element) => element.scrollTop)).toBeGreaterThan(100);
  await session.content.getByRole("button", { name: "状态", exact: true }).click();
  const leftScroll = await viewport.evaluate((element) => element.scrollTop);
  await result.hover();
  await session.content.mouse.wheel(0, 600);
  await expect.poll(() => result.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
  expect(await viewport.evaluate((element) => element.scrollTop)).toBe(leftScroll);
  const rightScroll = await result.evaluate((element) => element.scrollTop);
  await viewport.hover();
  await session.content.mouse.wheel(0, -600);
  await expect.poll(() => viewport.evaluate((element) => element.scrollTop)).toBe(0);
  expect(await result.evaluate((element) => element.scrollTop)).toBe(rightScroll);
  for (const element of [viewport, result]) {
    expect(await element.evaluate((element) => getComputedStyle(element).scrollbarWidth)).toBe(
      "none",
    );
    expect(
      await element.evaluate((element) => getComputedStyle(element, "::-webkit-scrollbar").display),
    ).toBe("none");
  }
  await expect(session.content.locator("pre.overflow-auto")).toHaveCount(0);
});

test("Demo 参数与结果分栏，窄窗排列正常，Header 与内容共享顶级窗口", async ({ page, native }) => {
  const session = await open(page, native);
  const parameters = session.content.getByRole("region", { name: "演示参数", exact: true });
  const results = session.content.getByRole("complementary", { name: "执行结果", exact: true });
  const checkLayout = async (columns: boolean) => {
    const left = await parameters.boundingBox();
    const right = await results.boundingBox();
    expect(columns ? right!.x >= left!.x + left!.width : right!.y > left!.y).toBe(true);
    expect(
      await session.content.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBe(true);
  };
  await checkLayout(true);
  await invoke(page, "window_set_size", { width: 480, height: 500, search: false });
  await expect.poll(() => session.content.evaluate(() => innerWidth)).toBeLessThanOrEqual(482);
  expect(await session.content.evaluate(() => innerWidth)).toBeGreaterThanOrEqual(470);
  await checkLayout(false);
  await invoke(page, "window_set_size", { width: 720, height: 500, search: false });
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
  const geometry = await shell!.evaluate(() => ({
    height:
      document.querySelector("section")!.getBoundingClientRect().bottom -
      document.querySelector('[data-slot="plugin-content"]')!.getBoundingClientRect().y,
  }));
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
    height: number;
    rootId: number;
    parentId: number;
    windowId: number;
    child: boolean;
  }>;
  const content = children.find((child) => Math.abs(child.height - geometry!.height * scale) <= 1)!;
  expect(content).toBeDefined();
  const surfaces = children.filter((child) => child.parentId === content.parentId);
  expect(surfaces.length).toBeGreaterThanOrEqual(2);
  for (const surface of surfaces) {
    expect(surface.child).toBe(true);
    expect(surface.rootId).toBe(content.parentId);
    expect(surface.windowId).not.toBe(surface.rootId);
  }
  await session.content.screenshot({ path: test.info().outputPath("demo-layout.png") });
});

test("Header 只保留分离与收回按钮，保留草稿与会话", async ({ page, native }) => {
  const session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).fill("直接操作保留草稿");
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "分离窗口", exact: true })).toBeVisible();
  await expect(page.locator("header:visible button[title]")).toHaveCount(1);
  await expect(page.getByRole("button", { name: "退出到后台", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "结束运行", exact: true })).toHaveCount(0);
  expect(headerMenus(native)).toHaveLength(0);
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
  await expect(shell!.getByRole("button", { name: "取消分离", exact: true })).toBeVisible();
  await expect(shell!.locator("header button[title]")).toHaveCount(1);
  await expect(shell!.getByRole("button", { name: "结束运行", exact: true })).toHaveCount(0);
  await expect(shell!.getByRole("button", { name: "关闭", exact: true })).toBeVisible();
  expect(headerMenus(native)).toHaveLength(0);
  await shell!.screenshot({ path: test.info().outputPath("direct-header.png") });
  await shell!.getByRole("button", { name: "取消分离", exact: true }).click();
  await expect.poll(() => shell!.isClosed()).toBe(true);
  await expect(session.content.getByLabel("演示文字", { exact: true })).toHaveValue(
    "直接操作保留草稿",
  );
  await expect(
    invoke(page, "plugin_session", { sessionId: session.sessionId }),
  ).resolves.toMatchObject({
    sessionId: session.sessionId,
    presentation: "embedded",
  });
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect.poll(() => session.content.isClosed()).toBe(true);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
});

test("SDK 菜单关闭后释放失焦保护，不抢回外部应用焦点", async ({ page, native }) => {
  const session = await open(page, native);
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...current.value, blurPolicy: "always" },
      expectedRevision: current.revision,
    },
  });
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await headerMenu(native);
  const focus = await nativeMenuAction(native.pid, "external");
  expect(focus.focusedProcessId).toBe(focus.probeProcessId);
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
});

test("SDK 菜单随页面迁移或销毁关闭，新窗口仍可打开菜单", async ({ page, native }) => {
  const session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await headerMenu(native);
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
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await headerMenu(native);
  await shell!.getByRole("button", { name: "关闭", exact: true }).click();
  await expect.poll(() => shell!.isClosed() && session.content.isClosed()).toBe(true);
  const next = await open(page, native);
  await next.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await headerMenu(native);
  await invoke(page, "plugin_control", { sessionId: next.sessionId, action: "close" });
  await expect.poll(() => next.content.isClosed()).toBe(true);
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
});

test("插件管理移除独立设置页按钮，独立设置会话的 Header 仍能结束会话", async ({ page, native }) => {
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "SDK 能力演示", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  await expect(page.getByRole("button", { name: "打开独立设置页", exact: true })).toHaveCount(0);
  await invoke(page, "plugins_settings_open", { pluginId: "com.sol.sdk-demo" });
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = pages(native).find((candidate) => candidate.url().includes("#view=plugin&"));
      return !!shell;
    })
    .toBe(true);
  await expect(shell!.locator("header")).toContainText("SDK 能力演示");
  await expect(shell!.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await expect(shell!.getByRole("button", { name: "分离窗口", exact: true })).toHaveCount(0);
  await expect(shell!.getByRole("button", { name: "取消分离", exact: true })).toHaveCount(0);
  await shell!.getByRole("button", { name: "关闭", exact: true }).click();
  await expect.poll(() => shell!.isClosed()).toBe(true);
  await expect.poll(() => headerMenus(native)).toHaveLength(0);
});
test("分离窗口保留原屏幕位置、DPI 与尺寸，快捷键可以取消分离", async ({ page, native }) => {
  const session = await open(page, native);
  const geometry = async (label: string) => ({
    position: await invoke(page, "plugin:window|outer_position", { label }),
    size: await invoke(page, "plugin:window|inner_size", { label }),
    scale: await invoke(page, "plugin:window|scale_factor", { label }),
  });
  const before = await geometry("main");
  await session.content.getByLabel("演示文字", { exact: true }).focus();
  await session.content.keyboard.press("Control+d");
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = pages(native).find((candidate) =>
        candidate.url().includes(`sessionId=${session.sessionId}`),
      );
      return !!shell;
    })
    .toBe(true);
  await expect.poll(() => geometry(`plugin-window-${session.sessionId}`)).toEqual(before);
  await shell!.locator("header").click();
  await shell!.keyboard.press("Control+d");
  await expect.poll(() => shell!.isClosed()).toBe(true);
});

test("启动器再次打开已分离窗口时还原最小化、置前并收起启动器", async ({ page, native }) => {
  const session = await open(page, native);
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
  const label = `plugin-window-${session.sessionId}`;
  await invoke(shell!, "plugin:window|minimize", { label });
  await expect.poll(() => invoke(page, "plugin:window|is_minimized", { label })).toBe(true);
  await invoke(page, "window_show");
  expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
  const reopened = await invoke<{ sessionId: string; reused: boolean }>(page, "plugins_run", {
    request: { commandId: `${demoId}:demo` },
  });
  expect(reopened).toMatchObject({ sessionId: session.sessionId, reused: true });
  await expect.poll(() => invoke(page, "plugin:window|is_minimized", { label })).toBe(false);
  expect(await invoke(page, "plugin:window|is_visible", { label })).toBe(true);
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
});

test("内置和普通插件重复授权均幂等，普通授权重启后保留", async ({ page, native }) => {
  for (let attempt = 0; attempt < 2; attempt++)
    await invoke(page, "plugins_http_authorize", { pluginId: demoId });
  const archive = fileURLToPath(
    new URL("../../../plugins/sdk-demo/artifacts/sdk-demo-0.1.0.zip", import.meta.url),
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: archive });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["http"] });
  for (let attempt = 0; attempt < 2; attempt++)
    await invoke(page, "plugins_http_authorize", { pluginId: "com.example.sdk-demo" });
  const restarted = await native.restart();
  const plugins = await invoke<PluginSummary[]>(restarted, "plugins_list");
  for (const id of [demoId, "com.example.sdk-demo"])
    expect(plugins.find((plugin) => plugin.id === id)?.http?.authorized).toBe(true);
});
