import { execFile } from "node:child_process";
import { cp, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginSessionInfo, PluginSummary } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";
import { inspectNativeMenu } from "../support/native-menu";
import { headerMenus } from "../support/header-menu";

const execute = promisify(execFile);
const demoId = "com.sol.sdk-demo";
const routingId = "com.sol.header-routing";
const toolbox = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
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
/**
 * 最小 ui 插件：进入时声明 subinput，并把 navigate/change 事件投影为列表选中项与输入值，
 * 用于验证 Header 按钮/根节点聚焦时的窗口级按键路由。
 */
async function installRouting(page: Page, native: NativeSession): Promise<void> {
  const path = join(native.root, "header-routing");
  await mkdir(join(path, "dist"), { recursive: true });
  await mkdir(join(path, "assets"), { recursive: true });
  await cp(join(toolbox, "assets/icon.svg"), join(path, "assets/icon.svg"));
  await cp(sdk, join(path, "dist/sdk.mjs"));
  await writeFile(
    join(path, "sol.plugin.json"),
    JSON.stringify({
      id: routingId,
      name: "Header 按键路由",
      version: "0.1.0",
      engines: { sol: "^0.1.0" },
      icon: "assets/icon.svg",
      commands: [
        {
          code: "routing",
          name: "Header 按键路由",
          type: "ui",
          entry: "dist/index.html",
          presentation: "embedded",
          detachable: true,
          instance: "single",
          matches: [{ type: "keyword", value: "header routing" }],
        },
      ],
      permissions: [],
    }),
  );
  await writeFile(
    join(path, "dist/index.html"),
    `<!doctype html><html><body>
<ul aria-label="路由列表">
<li data-index="0" aria-selected="true">零</li>
<li data-index="1" aria-selected="false">一</li>
<li data-index="2" aria-selected="false">二</li>
</ul>
<pre aria-label="路由状态"></pre>
<script type="module" src="./routing.mjs"></script>
</body></html>`,
  );
  await writeFile(
    join(path, "dist/routing.mjs"),
    `import { sol } from './sdk.mjs';
const state = { selected: 0, value: '', events: [] };
globalThis.__routing = state;
const lifecycle = [];
globalThis.__routingLifecycle = lifecycle;
sol.lifecycle.onShow(() => lifecycle.push('show'));
sol.lifecycle.onHide(() => lifecycle.push('hide'));
sol.lifecycle.onDetached(() => lifecycle.push('detached'));
sol.lifecycle.onAttached(() => lifecycle.push('attached'));
const defaults = { cancel: false, events: [] };
globalThis.__routingDefaults = defaults;
sol.ui.onDefaultAction((event) => {
  if (defaults.cancel) event.preventDefault();
  defaults.events.push({ action: event.action, source: event.source, defaultPrevented: event.defaultPrevented });
});
const items = Array.from(document.querySelectorAll('[data-index]'));
const status = document.querySelector('[aria-label="路由状态"]');
function render() {
  for (const item of items)
    item.setAttribute('aria-selected', String(Number(item.dataset.index) === state.selected));
  status.textContent = JSON.stringify(state);
}
sol.ui.onSubInput((event) => {
  state.events.push(event);
  if (event.event === 'navigate') {
    if (event.direction === 'down') state.selected = Math.min(items.length - 1, state.selected + 1);
    if (event.direction === 'up') state.selected = Math.max(0, state.selected - 1);
  }
  if (event.event === 'change') state.value = event.value;
  render();
});
sol.lifecycle.onEnter(() => {
  sol.ui.setSubInput({ value: '', placeholder: '路由过滤' }).catch(() => {});
  render();
});
render();
sol.commands.ready();`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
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
  await expect(page.locator("header.bg-card")).toContainText("设置");
  await expect(page.getByRole("button", { name: "插件管理", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await page.screenshot({ path: test.info().outputPath("settings-page.png") });
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "分离窗口", exact: true })).toBeVisible();
  await expect(page.locator('[data-slot="dropdown-menu-content"]')).toHaveCount(0);
  expect(headerMenus(native)).toHaveLength(0);
  await page.getByRole("button", { name: "插件配置", exact: true }).click();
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
  await expect(page.getByRole("button", { name: "插件配置", exact: true })).toBeEnabled();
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
  const pin = settings.getByRole("button", { name: "固定窗口", exact: true });
  await expect(pin).toBeVisible();
  await pin.click();
  await expect(settings.getByRole("button", { name: "取消固定", exact: true })).toBeVisible();
  expect(await invoke(settings, "plugin:window|is_always_on_top", { label: "settings" })).toBe(
    true,
  );
  await expect(settings.getByRole("button", { name: "插件配置", exact: true })).toBeVisible();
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

test("从分离插件管理打开插件时收起设置并聚焦插件", async ({ page, native }) => {
  await installRouting(page, native);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await expect(page.getByRole("button", { name: "插件管理", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  const created = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const settings = await created;
  await expect
    .poll(async () => {
      try {
        return await invoke<boolean>(page, "plugin:window|is_visible", { label: "settings" });
      } catch {
        return false;
      }
    })
    .toBe(true);
  const manager = settings.getByRole("region", { name: "插件管理" });
  await manager.getByRole("button", { name: "Header 按键路由", exact: true }).click();
  await manager.getByRole("button", { name: "打开", exact: true }).click();
  // 插件接管前台：分离设置窗口收起，主窗口显示插件视图并聚焦 Header 输入。
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "settings" }))
    .toBe(false);
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect(page.getByRole("textbox", { name: "路由过滤", exact: true })).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (document.activeElement as HTMLElement | null)?.getAttribute("aria-label"),
      ),
    )
    .toBe("路由过滤");
  // 运行中标记：重新打开分离设置，卡片显示绿点与“结束运行”。
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await expect
    .poll(async () => {
      try {
        return await invoke<boolean>(page, "plugin:window|is_visible", { label: "settings" });
      } catch {
        return false;
      }
    })
    .toBe(true);
  // 打开按钮保持“打开”；点击运行状态弹出结束运行确认。
  await expect(manager.getByRole("button", { name: "打开", exact: true })).toBeVisible();
  await manager.getByRole("button", { name: "运行中", exact: true }).first().click();
  const dialog = settings.getByRole("alertdialog");
  await expect(dialog.getByRole("button", { name: "结束运行", exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "结束运行", exact: true }).click();
  // 结束后插件页面关闭，运行中状态消失，“打开”按钮不变。
  await expect(page.getByRole("textbox", { name: "路由过滤", exact: true })).toHaveCount(0);
  await expect(manager.getByRole("button", { name: "打开", exact: true })).toBeVisible();
  await expect(manager.getByRole("button", { name: "运行中", exact: true })).toHaveCount(0);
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
  // embedded 的 Esc 是“返回搜索”：隐藏内容页并保留会话，不销毁页面。
  expect(session.content.isClosed()).toBe(false);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  expect(await invoke(page, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    presentation: "embedded",
  });
  session = await open(page, native);
  await page.locator("header.bg-card").click();
  await page.keyboard.press("Escape");
  expect(session.content.isClosed()).toBe(false);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  session = await open(page, native);
  await session.content.getByRole("button", { name: "窗口与 UI", exact: true }).click();
  await session.content.getByRole("button", { name: /切换 Esc 行为/ }).click();
  await expect
    .poll(
      async () =>
        (await invoke<PluginSessionInfo>(page, "plugin_session", { sessionId: session.sessionId }))
          .escapeEnabled,
    )
    .toBe(false);
  await session.content.getByLabel("演示文字", { exact: true }).focus();
  await session.content.keyboard.press("Escape");
  await page.locator("header.bg-card").click();
  await page.keyboard.press("Escape");
  await page.waitForTimeout(300); // 超过后台关闭延迟，确认禁用 Esc 后页面不会被异步销毁。
  expect(session.content.isClosed()).toBe(false);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toHaveCount(0);
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" });
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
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

test("生命周期按动作通知显示、隐藏、分离与嵌入，重复状态不重复通知", async ({ page, native }) => {
  await installRouting(page, native);
  const run = () =>
    invoke<{ sessionId: string }>(page, "plugins_run", {
      request: { commandId: `${routingId}:routing` },
    });
  const { sessionId } = await run();
  let content: Page | undefined;
  await expect
    .poll(() => {
      content = pages(native).find((candidate) =>
        candidate.url().includes(`${routingId}/dist/index.html`),
      );
      return !!content;
    })
    .toBe(true);
  const events = () => content!.evaluate(() => (globalThis as any).__routingLifecycle);
  const input = page.getByRole("textbox", { name: "路由过滤", exact: true });
  await expect(input).toBeVisible();
  await expect.poll(events).toEqual(["show"]);
  await invoke(page, "window_hide");
  await expect.poll(events).toEqual(["show", "hide"]);
  expect((await run()).sessionId).toBe(sessionId);
  await expect(input).toBeVisible();
  await expect.poll(events).toEqual(["show", "hide", "show"]);
  const created = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const shell = await created;
  const attach = shell.getByRole("button", { name: "取消分离", exact: true });
  await expect(attach).toBeVisible();
  await expect.poll(events).toEqual(["show", "hide", "show", "detached"]);
  await attach.click();
  await expect(input).toBeVisible();
  await expect.poll(events).toEqual(["show", "hide", "show", "detached", "attached"]);
  expect(await invoke(page, "plugin_session", { sessionId })).toMatchObject({
    presentation: "embedded",
  });
});

test("插件可逐次取消 Header 与内容的默认动作，放行后仍按来路返回和分离", async ({
  page,
  native,
}) => {
  await installRouting(page, native);
  const run = () =>
    invoke<{ sessionId: string }>(page, "plugins_run", {
      request: { commandId: `${routingId}:routing` },
    });
  const { sessionId } = await run();
  let content: Page | undefined;
  await expect
    .poll(() => {
      content = pages(native).find((candidate) =>
        candidate.url().includes(`${routingId}/dist/index.html`),
      );
      return !!content;
    })
    .toBe(true);
  const input = page.getByRole("textbox", { name: "路由过滤", exact: true });
  await expect(input).toBeVisible();
  await expect.poll(() => content!.evaluate(() => document.visibilityState)).toBe("visible");
  const setCancel = (cancel: boolean) =>
    content!.evaluate((value) => {
      (globalThis as any).__routingDefaults.cancel = value;
    }, cancel);
  const pressContent = async (key: string) => {
    await content!.locator("body").click();
    await content!.keyboard.press(key);
  };
  const observed = () => content!.evaluate(() => (globalThis as any).__routingDefaults.events);
  await setCancel(true);
  const expected: object[] = [];
  for (const source of ["content", "header"] as const) {
    for (const [key, action] of [
      ["Escape", "escape"],
      ["Control+d", "toggleDetached"],
    ]) {
      if (source === "content") await pressContent(key!);
      else {
        await input.focus();
        await page.keyboard.press(key!);
      }
      expected.push({ action, source, defaultPrevented: true });
      await expect.poll(observed).toEqual(expected);
      expect(await invoke(page, "plugin_session", { sessionId })).toMatchObject({
        presentation: "embedded",
      });
      expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
      await expect(input).toBeVisible();
    }
  }
  // 同一个监听器放行后，内容快捷键分离；分离窗口的 ESC 也可逐次取消。
  await setCancel(false);
  const created = native.browser.contexts()[0]!.waitForEvent("page");
  await pressContent("Control+d");
  const shell = await created;
  const detachedInput = shell.getByRole("textbox", { name: "路由过滤", exact: true });
  await expect(detachedInput).toBeVisible();
  await setCancel(true);
  for (const source of ["content", "header"] as const) {
    if (source === "content") await pressContent("Escape");
    else {
      await detachedInput.focus();
      await shell.keyboard.press("Escape");
    }
    await expect
      .poll(async () => (await observed()).at(-1))
      .toEqual({
        action: "escape",
        source,
        defaultPrevented: true,
      });
    expect(
      await invoke(page, "plugin:window|is_minimized", { label: `plugin-window-${sessionId}` }),
    ).toBe(false);
  }
  await setCancel(false);
  await detachedInput.focus();
  await shell.keyboard.press("Control+d");
  await expect(input).toBeVisible();
  expect(await invoke(page, "plugin_session", { sessionId })).toMatchObject({
    presentation: "embedded",
  });
  const search = page.getByRole("combobox", { name: "搜索应用", exact: true });
  await pressContent("Escape");
  await expect(search).toBeVisible();
  await run();
  await expect(input).toBeVisible();
  await input.focus();
  await page.keyboard.press("Escape");
  await expect(search).toBeVisible();
});

test("启动器首次显示、从设置返回及分离设置后保持水平居中", async ({ page, native }) => {
  const checkLauncher = async () => {
    await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
    await expect
      .poll(async () => {
        const label = "main";
        const [position, size, monitor] = await Promise.all([
          invoke<{ x: number; y: number }>(page, "plugin:window|outer_position", { label }),
          invoke<{ width: number; height: number }>(page, "plugin:window|outer_size", { label }),
          invoke<{
            scaleFactor: number;
            workArea: {
              position: { x: number; y: number };
              size: { width: number; height: number };
            };
          }>(page, "plugin:window|current_monitor", { label }),
        ]);
        const area = monitor.workArea;
        const x = area.position.x + Math.floor(Math.max(0, area.size.width - size.width) / 2);
        const y =
          area.position.y +
          Math.min(
            Math.round(120 * monitor.scaleFactor),
            Math.max(0, area.size.height - size.height),
          );
        return {
          width: Math.round(size.width / monitor.scaleFactor),
          offset: Math.abs(position.x - x) + Math.abs(position.y - y),
        };
      })
      .toEqual({ width: 720, offset: 0 });
  };
  await checkLauncher();
  for (const action of ["return", "detach"]) {
    await invoke(page, "commands_run", { commandId: "sol:settings" });
    await expect(page.locator("header.bg-card")).toContainText("设置");
    await expect
      .poll(async () => {
        const [size, scale] = await Promise.all([
          invoke<{ width: number }>(page, "plugin:window|inner_size", { label: "main" }),
          invoke<number>(page, "plugin:window|scale_factor", { label: "main" }),
        ]);
        return Math.round(size.width / scale);
      })
      .toBe(900);
    if (action === "return") {
      await page.keyboard.press("Escape");
    } else {
      const newPage = native.browser.contexts()[0]!.waitForEvent("page");
      await page.getByRole("button", { name: "分离窗口", exact: true }).click();
      await expect((await newPage).locator("header.bg-card")).toContainText("设置");
    }
    await checkLauncher();
    await invoke(page, "window_hide");
    await invoke(page, "window_show");
    await checkLauncher();
  }
});

test("记住上次位置时返回启动器及展开搜索结果保留窗口锚点", async ({ page }) => {
  const label = "main";
  const scale = await invoke<number>(page, "plugin:window|scale_factor", { label });
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  await expect(page.locator("header.bg-card")).toContainText("设置");
  await expect
    .poll(() => invoke(page, "plugin:window|inner_size", { label }))
    .toMatchObject({ width: Math.round(900 * scale) });
  const position = await invoke(page, "plugin:window|outer_position", { label });
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...current.value, windowPosition: "remember" },
      expectedRevision: current.revision,
    },
  });
  await page.keyboard.press("Escape");
  const input = page.getByRole("combobox", { name: "搜索应用", exact: true });
  await expect(input).toBeVisible();
  await expect
    .poll(() => invoke(page, "plugin:window|inner_size", { label }))
    .toMatchObject({ width: Math.round(720 * scale) });
  expect(await invoke(page, "plugin:window|outer_position", { label })).toEqual(position);
  await input.fill("Sol E2E Probe");
  await expect(page.getByRole("option", { name: "Sol E2E Probe" }).first()).toBeVisible();
  await expect
    .poll(
      async () =>
        (await invoke<{ height: number }>(page, "plugin:window|inner_size", { label })).height,
    )
    .toBeGreaterThan(58 * scale);
  expect(await invoke(page, "plugin:window|outer_position", { label })).toEqual(position);
});

test("窗口默认顶部距离统一应用于启动器、分离设置和插件窗口", async ({ page, native }) => {
  const session = await open(page, native);
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "detach" });
  await invoke(page, "window_open_settings");
  for (const top of [120, 160, 240]) {
    const current = await nativeSettings(page);
    await invoke(page, "settings_save", {
      request: { value: { ...current.value, windowTop: top }, expectedRevision: current.revision },
    });
    for (const label of ["main", "settings", `plugin-window-${session.sessionId}`]) {
      await expect
        .poll(
          async () => {
            const [position, size, monitor] = await Promise.all([
              invoke<{ x: number; y: number }>(page, "plugin:window|outer_position", { label }),
              invoke<{ width: number; height: number }>(page, "plugin:window|outer_size", {
                label,
              }),
              invoke<{
                scaleFactor: number;
                workArea: {
                  position: { x: number; y: number };
                  size: { width: number; height: number };
                };
              }>(page, "plugin:window|current_monitor", { label }),
            ]);
            const area = monitor.workArea;
            const x = area.position.x + Math.floor(Math.max(0, area.size.width - size.width) / 2);
            const y =
              area.position.y +
              Math.min(
                Math.round(top * monitor.scaleFactor),
                Math.max(0, area.size.height - size.height),
              );
            return Math.abs(position.x - x) + Math.abs(position.y - y);
          },
          { message: `${label}: default top ${top}` },
        )
        .toBeLessThanOrEqual(1);
    }
  }
});

test("立即失焦策略下分离设置反复最小化和恢复后保持显示", async ({ page }) => {
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...current.value, blurPolicy: "always" },
      expectedRevision: current.revision,
    },
  });
  await invoke(page, "window_open_settings");
  for (let round = 0; round < 5; round++) {
    await invoke(page, "window_control", { target: "settings", action: "minimize" });
    await expect
      .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label: "settings" }))
      .toBe(true);
    await invoke(page, "window_open_settings");
    await page.waitForTimeout(250); // 超过失焦处理的延迟，确认恢复后的窗口不会再次最小化。
    expect(await invoke(page, "plugin:window|is_visible", { label: "settings" })).toBe(true);
    expect(await invoke(page, "plugin:window|is_minimized", { label: "settings" })).toBe(false);
  }
});

test("插件快捷键首次打开，再次按下隐藏，第三次恢复同一插件", async ({ page, native }) => {
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        quickActions: [
          {
            id: "qa-e2e-toggle",
            accelerator: "Ctrl+Alt+Shift+F12",
            kind: "command",
            commandId: `${demoId}:demo`,
            query: null,
            target: null,
            title: null,
            enabled: true,
          },
        ],
      },
      expectedRevision: current.revision,
    },
  });
  await invoke(page, "window_hide");
  const send = () =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F12}')",
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  await send();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect
    .poll(() =>
      pages(native).some((candidate) => candidate.url().includes(`${demoId}/dist/index.html`)),
    )
    .toBe(true);
  // 再次按下隐藏启动器；第三次按下恢复同一插件。
  await send();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await send();
  await expect(page.locator("header.bg-card")).toContainText("SDK 能力演示");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  const latest = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...latest.value, quickActions: [] },
      expectedRevision: latest.revision,
    },
  });
});

test("快捷键打开插件按来路返回：设置页回设置，直接唤起则隐藏", async ({ page, native }) => {
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        quickActions: [
          {
            id: "qa-e2e-back",
            accelerator: "Ctrl+Alt+Shift+F9",
            kind: "command",
            commandId: `${demoId}:demo`,
            query: null,
            target: null,
            title: null,
            enabled: true,
          },
        ],
      },
      expectedRevision: current.revision,
    },
  });
  const send = () =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F9}')",
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  const content = () =>
    pages(native).find(
      (candidate) => candidate.url().includes(`${demoId}/dist/index.html`) && !candidate.isClosed(),
    )!;
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  await expect(page.getByRole("button", { name: "常规", exact: true })).toBeVisible();
  await page.waitForTimeout(200); // 等前端把 settings 视图同步给宿主。
  await send();
  await expect.poll(() => content() !== undefined).toBe(true);
  // 内容页创建早于导航与显示，需等插件真正可见后再按 ESC。
  await expect(page.locator("header.bg-card").filter({ hasText: "SDK 能力演示" })).toBeVisible();
  await expect.poll(() => content().evaluate(() => document.visibilityState)).toBe("visible");
  // 从设置页唤起插件：内容区 ESC 退回设置页，而不是隐藏或直接回搜索。
  await content().keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "常规", exact: true })).toBeVisible();
  expect(await invoke<boolean>(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  // 搜索框可见时用快捷键唤起：仍视为直接唤起，ESC 隐藏启动器。
  await send();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect.poll(() => content() !== undefined).toBe(true);
  await content().keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  // ESC 隐藏后复位到搜索：主唤起键再次显示搜索框。
  await invoke(page, "window_show");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await invoke(page, "window_hide");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  // 窗口隐藏时直接快捷键唤起：ESC 同样隐藏。
  await send();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect.poll(() => content() !== undefined).toBe(true);
  await content().keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  // 主唤起键隐藏/恢复插件：恢复后的 ESC 来路为搜索。
  await send();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect.poll(() => content() !== undefined).toBe(true);
  await invoke(page, "window_toggle");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await invoke(page, "window_toggle");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await content().keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  expect(await invoke<boolean>(page, "plugin:window|is_visible", { label: "main" })).toBe(true);
  const latest = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...latest.value, quickActions: [] },
      expectedRevision: latest.revision,
    },
  });
});

test("快捷键切换分离窗口只收起搜索态启动器，设置页保持可见", async ({ page, native }) => {
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        quickActions: [
          {
            id: "qa-e2e-detached",
            accelerator: "Ctrl+Alt+Shift+F10",
            kind: "command",
            commandId: `${demoId}:window-host`,
            query: null,
            target: null,
            title: null,
            enabled: true,
          },
        ],
      },
      expectedRevision: current.revision,
    },
  });
  const send = () =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F10}')",
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  const visible = (label: string) => invoke<boolean>(page, "plugin:window|is_visible", { label });
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  await expect(page.locator("header.bg-card")).toContainText("设置");
  await send();
  await expect
    .poll(() =>
      pages(native).some((candidate) => candidate.url().includes(`${demoId}/dist/windows.html`)),
    )
    .toBe(true);
  const sessionId = new URLSearchParams(
    pages(native)
      .find((candidate) => candidate.url().includes("sessionId="))!
      .url()
      .split("#")[1],
  ).get("sessionId")!;
  const label = `plugin-window-${sessionId}`;
  await expect.poll(() => visible(label)).toBe(true);
  await page.waitForTimeout(300); // 超过失焦处理延迟，确认设置视图没有被失焦逻辑收起。
  expect(await visible("main")).toBe(true);
  await expect(page.locator("header.bg-card")).toContainText("设置");
  // 第二次按下隐藏分离窗口，第三次按下恢复：设置页始终不被收起。
  await send();
  await expect.poll(() => visible(label)).toBe(false);
  await send();
  await expect.poll(() => visible(label)).toBe(true);
  await page.waitForTimeout(300);
  expect(await visible("main")).toBe(true);
  await expect(page.locator("header.bg-card")).toContainText("设置");
  // 回到搜索态后，显示分离窗口会显式收起启动器。
  await invoke(page, "window_show");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await send();
  await expect.poll(() => visible("main")).toBe(false);
  await expect.poll(() => visible(label)).toBe(true);
  const latest = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...latest.value, quickActions: [] },
      expectedRevision: latest.revision,
    },
  });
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
  await expect(shell!.locator("header.bg-card")).toContainText("SDK 能力演示");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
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
      session.content.evaluate((width) => Math.abs(innerWidth - width), geometry.content.width),
    )
    .toBeLessThanOrEqual(1.5); // CSS 与物理像素换算允许亚像素误差。
  // 内容 WebView 的 DOM viewport 必须与外壳内容区一致；1px 宿主边框允许亚像素取整误差。
  const viewport = await session.content.evaluate(() => ({
    width: innerWidth,
    height: innerHeight,
  }));
  expect(Math.abs(viewport.width - geometry.content.width)).toBeLessThanOrEqual(2);
  expect(Math.abs(viewport.height - geometry.content.height)).toBeLessThanOrEqual(2);
  // 内容 WebView 是独立原生子窗口；用屏幕坐标复核它确实位于外壳内容区，
  // 不依赖 WebView2 下不稳定的 EnumChildWindows 枚举。
  const positioned = async () => {
    const [shellPoint, contentPoint] = await Promise.all([
      shell!.evaluate(() => ({ x: screenX, y: screenY })),
      session.content.evaluate(() => ({ x: screenX, y: screenY })),
    ]);
    return (
      Math.abs(contentPoint.x - shellPoint.x - geometry.content.x) <= 2 &&
      Math.abs(contentPoint.y - shellPoint.y - geometry.content.y) <= 2
    );
  };
  await expect.poll(positioned, { timeout: 5_000 }).toBe(true);
  await shell!.screenshot({ path: test.info().outputPath("detached-header.png"), timeout: 5_000 });
  // 工件截图受 WebView2 字体加载时机影响，失败不改变行为断言。
  await session.content
    .screenshot({ path: test.info().outputPath("detached-content.png"), timeout: 5_000 })
    .catch(() => {});
  // 分离窗口的 Esc 只最小化：会话、页面与分离状态保留。
  await shell!.locator("header.bg-card").click();
  await shell!.keyboard.press("Escape");
  const windowLabel = `plugin-window-${session.sessionId}`;
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label: windowLabel }))
    .toBe(true);
  expect(shell!.isClosed()).toBe(false);
  expect(session.content.isClosed()).toBe(false);
  expect(await invoke(shell!, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    presentation: "detached",
  });
  // 再次执行同一指令恢复最小化的分离窗口并聚焦。
  await invoke(page, "plugins_run", { request: { commandId: `${demoId}:demo` } });
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_minimized", { label: windowLabel }))
    .toBe(false);
  // 关闭按钮只收起窗口：不结束会话、不取消分离，重新打开仍显示原分离窗口。
  await shell!.getByRole("button", { name: "关闭", exact: true }).click();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: windowLabel }))
    .toBe(false);
  expect(shell!.isClosed()).toBe(false);
  expect(session.content.isClosed()).toBe(false);
  expect(await invoke(shell!, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    presentation: "detached",
  });
  await invoke(page, "plugins_run", { request: { commandId: `${demoId}:demo` } });
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: windowLabel }))
    .toBe(true);
  // 结束运行仍由更多菜单负责：显式 close 动作销毁会话。
  await invoke(shell!, "plugin_control", {
    sessionId: session.sessionId,
    action: "close",
  }).catch((error) => {
    // 关闭会销毁外壳页面，允许 IPC 在响应前断开。
    if (!shell!.isClosed()) throw error;
  });
  await expect.poll(() => session.content.isClosed()).toBe(true);
});

test("Header 按钮聚焦时方向键切换插件列表，字符进入 subinput", async ({ page, native }) => {
  await installRouting(page, native);
  const { sessionId } = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: `${routingId}:routing` },
  });
  let content: Page | undefined;
  await expect
    .poll(() => {
      content = pages(native).find(
        (candidate) =>
          candidate.url().includes(`${routingId}/dist/index.html`) && !candidate.isClosed(),
      );
      return !!content;
    })
    .toBe(true);
  await expect(page.getByRole("textbox", { name: "路由过滤", exact: true })).toBeVisible();
  const created = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const shell = await created;
  await expect(shell.locator("header.bg-card")).toContainText("Header 按键路由");
  await expect(shell.getByRole("textbox", { name: "路由过滤", exact: true })).toBeVisible();
  // 外壳页先挂载 Header，宿主随后才显示窗口；真实交互从窗口可见后开始。
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", { label: `plugin-window-${sessionId}` }),
    )
    .toBe(true);
  // 固定按钮属于 Header 交互控件：点击后焦点在按钮上，不在 subinput。
  await shell.getByRole("button", { name: "固定窗口", exact: true }).click();
  await expect(shell.getByRole("button", { name: "取消固定", exact: true })).toBeVisible();
  expect(
    await shell.evaluate(() =>
      (document.activeElement as HTMLElement | null)?.getAttribute("aria-label"),
    ),
  ).toBe("取消固定");
  await shell.keyboard.press("ArrowDown");
  await expect.poll(() => content!.evaluate(() => (globalThis as any).__routing?.selected)).toBe(1);
  expect(
    await content!.evaluate(() =>
      document.querySelector('[data-index="1"]')?.getAttribute("aria-selected"),
    ),
  ).toBe("true");
  await shell.keyboard.press("z");
  await expect(shell.getByRole("textbox", { name: "路由过滤", exact: true })).toHaveValue("z");
  await expect.poll(() => content!.evaluate(() => (globalThis as any).__routing?.value)).toBe("z");
  expect(await invoke(shell, "plugin_session", { sessionId })).toMatchObject({
    sessionId,
    presentation: "detached",
  });
});

test("独立 demo 包可安装，官方版脚本、资产和密钥入口可运行", async ({ page, native }) => {
  const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
  expect(plugins.find((plugin) => plugin.id === demoId)).toMatchObject({
    source: "sol-official-market",
  });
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
    )?.id,
  ).toBe("com.example.sdk-demo");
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

test("SDK 内容右键不弹宿主菜单，Header 直接取消分离保留草稿和调用", async ({ page, native }) => {
  const session = await open(page, native);
  await session.content.getByLabel("演示文字", { exact: true }).fill("菜单和取消分离保留");
  const count = pages(native).length;
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  // Plan 1 起插件内容右键只阻止 WebView 默认菜单，不再由宿主代弹“更多”。
  await session.content.getByLabel("演示文字", { exact: true }).click({ button: "right" });
  await page.waitForTimeout(500);
  expect(headerMenus(native)).toHaveLength(0);
  expect((await inspectNativeMenu(native.pid)).menus).toHaveLength(0);
  expect(pages(native)).toHaveLength(count);
  await expect(session.content.locator("sol-host-menu")).toHaveCount(0);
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
  await expect(shell!.locator("header.bg-card")).toContainText("SDK 能力演示");
  await shell!.getByRole("button", { name: "取消分离", exact: true }).click();
  await expect.poll(() => shell!.isClosed()).toBe(true);
  await expect(page.locator("header.bg-card")).toContainText("SDK 能力演示");
  await expect(session.content.getByLabel("演示文字", { exact: true })).toHaveValue(
    "菜单和取消分离保留",
  );
  expect(await invoke(page, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    sessionId: session.sessionId,
    presentation: "embedded",
  });
});
