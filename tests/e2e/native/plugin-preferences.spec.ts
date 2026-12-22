import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import {
  DEFAULT_PLUGIN_PREFERENCES,
  type PluginHostPreferences,
  type SolSettings,
  type UsageRecord,
} from "@sol/core";
import {
  ensureOfficialPlugins,
  expect,
  invoke,
  lockConfiguration,
  nativeSettings,
  powershell,
  test,
  type NativeSession,
} from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const pages = (native: NativeSession) => native.browser.contexts()[0]!.pages();
const contents = (native: NativeSession) =>
  pages(native).filter((page) => page.url().includes(`${pluginId}/dist/index.html`));
async function save(
  page: Page,
  values: Partial<SolSettings> = {},
  preferences?: Partial<PluginHostPreferences>,
) {
  const current = await nativeSettings(page);
  return invoke(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        ...values,
        ...(preferences
          ? {
              pluginPreferences: {
                ...current.value.pluginPreferences,
                [pluginId]: {
                  ...DEFAULT_PLUGIN_PREFERENCES,
                  ...current.value.pluginPreferences[pluginId],
                  ...preferences,
                },
              },
            }
          : {}),
      },
      expectedRevision: current.revision,
    },
  });
}
async function install(page: Page, native: NativeSession, readyDelay = 0, settingsEntry = true) {
  const path = join(native.root, "preferences-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  const ui = manifest.commands[1];
  manifest.commands = [
    ui,
    { ...ui, code: "other", detachable: false },
    { ...ui, code: "detached", presentation: "detached", detachable: undefined },
    { ...ui, code: "overlay", presentation: "overlay", detachable: undefined },
    manifest.commands[0],
  ];
  manifest.permissions = ["screen:capture"];
  if (!settingsEntry) delete manifest.settingsEntry;
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/index.html"),
    '<!doctype html><input aria-label="草稿"><pre></pre><script type="module" src="./preferences.mjs"></script>',
  );
  await writeFile(
    join(path, "dist/preferences.mjs"),
    `import { sol } from './sdk.mjs';
    globalThis.ctx = null; globalThis.enters = 0; globalThis.leaves = 0;
    sol.lifecycle.onEnter(context => { globalThis.ctx = context; globalThis.enters++; document.querySelector('pre').textContent = JSON.stringify(context); });
    sol.lifecycle.onLeave(() => globalThis.leaves++);
    sol.lifecycle.onDispose(() => localStorage.setItem('disposed:' + globalThis.ctx?.sessionId, '1'));
    const delay = Number(localStorage.getItem('sol-test-next-ready-delay') || ${readyDelay});
    if (delay) setTimeout(() => sol.commands.ready(), delay); else sol.commands.ready();`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
  return path;
}
async function open(page: Page, native: NativeSession, code = "inspect") {
  const session = await invoke<{ sessionId: string; invocationId: string; reused: boolean }>(
    page,
    "plugins_run",
    { request: { commandId: `${pluginId}:${code}` } },
  );
  await expect
    .poll(async () => {
      for (const content of contents(native))
        if (
          await content.evaluate(
            (id) => (globalThis as any).ctx?.sessionId === id,
            session.sessionId,
          )
        )
          return true;
      return false;
    })
    .toBe(true);
  let content: Page | undefined;
  for (const view of contents(native))
    if (await view.evaluate((id) => (globalThis as any).ctx?.sessionId === id, session.sessionId))
      content = view;
  return { ...session, content: content! };
}
let sequence = 0;
const bridge = (page: Page, method: string, params: object = {}, invocationId?: string) =>
  invoke(page, "plugin_bridge", {
    request: { requestId: `preferences-${++sequence}`, method, params, invocationId },
  });
const complete = (session: Awaited<ReturnType<typeof open>>) =>
  bridge(session.content, "commands.complete", { result: {} }, session.invocationId);
const shell = (native: NativeSession, id: string) =>
  pages(native).find((page) => page.url().includes(`sessionId=${id}`))!;
const usage = (page: Page) => invoke<UsageRecord[]>(page, "usage_list", { limit: 100 });

for (const [id, code] of [
  ["com.sol.screenshot", "capture"],
  ["com.sol.screen-recorder", "record"],
] as const) {
  test(`${id} 从启动器和独立插件窗口接管首次 Esc`, async ({ page, native }) => {
    await install(page, native);
    await ensureOfficialPlugins(page, [id]);
    await save(page, {
      quickActions: [
        {
          id: "selection",
          kind: "command",
          commandId: `${id}:${code}`,
          target: null,
          query: "",
          accelerator: "Alt+J",
          enabled: true,
          title: "选区",
        },
      ],
    });
    await invoke(page, "window_show");
    const press = (keys: string) =>
      powershell(`$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('${keys}')`);
    const overlay = () =>
      pages(native).find((view) => view.url().includes(`${id}/dist/index.html`));
    const shortcut = fileURLToPath(
      new URL("../../fixtures/selection-shortcut.ps1", import.meta.url),
    );
    for (const detached of [false, true]) {
      const owner = detached ? (await open(page, native, "detached")).content : page;
      await expect.poll(() => owner.evaluate(() => document.hasFocus())).toBe(true);
      expect(powershell(`& '${shortcut}' ${native.pid}`)).toBe("False");
      await expect.poll(() => !!overlay()).toBe(true);
      const selection = overlay()!.locator(".cursor-crosshair").first();
      await expect(selection).toBeVisible();
      expect(await owner.evaluate(() => document.hasFocus())).toBe(true);
      const view = overlay()!;
      const { x, y, right } = await view.evaluate(() => {
        const right = innerWidth - 56;
        return {
          x: Math.round(right * devicePixelRatio),
          y: Math.round((innerHeight / 2) * devicePixelRatio),
          right,
        };
      });
      // CDP 的鼠标事件不会触发 Windows 的窗口激活流程。
      powershell(`& '${shortcut}' ${native.pid} ${x} ${y}`);
      const toolbar = view
        .locator(".fixed.z-30")
        .filter({ has: view.getByTitle(/^取消/) })
        .first();
      await expect(toolbar).toBeVisible();
      expect(await toolbar.evaluate((el) => el.getBoundingClientRect().right)).toBeCloseTo(
        right,
        0,
      );
      press("{ESC}");
      await expect(toolbar).toBeHidden();
      await expect(view.locator("canvas")).toHaveCount(0);
      if (!detached) {
        const input = owner.getByRole("combobox", { name: "搜索应用", exact: true });
        // 即使隐藏窗口持有系统焦点，document.hasFocus() 也可能仍返回 true。
        press("7");
        await expect(input).toHaveValue("7");
        press("{BACKSPACE}");
        continue;
      }
      const region = fileURLToPath(
        new URL("../../fixtures/plugin-window-region.ps1", import.meta.url),
      );
      const windows = () => JSON.parse(powershell(`& '${region}' ${native.pid}`)).length;
      const baseline = windows();
      press("%j");
      await expect(selection).toBeVisible();
      expect(windows()).toBe(baseline + 1);
      if (code === "capture") {
        // 首次 Esc 只退出标注工具，保留已选区域。
        const view = overlay()!;
        await view.keyboard.press("Space");
        const rect = view.locator('[title^="矩形"]').first();
        await rect.evaluate((button: HTMLElement) => button.click());
        await expect(selection).toBeVisible();
        press("{ESC}");
        await expect(view.locator(".cursor-default").first()).toBeVisible();
        expect(windows()).toBe(baseline + 1);
      }
      press("{ESC}");
      await expect.poll(windows).toBe(baseline);
      expect(await owner.evaluate(() => document.hasFocus())).toBe(true);
    }
  });
}

test("菜单重载创建新会话，保留查询与输入，清空草稿且不重复使用计数", async ({ page, native }) => {
  await install(page, native);
  let current = await open(page, native);
  await invoke(page, "plugins_run", {
    request: {
      commandId: `${pluginId}:inspect`,
      query: "重载保留",
      input: { kind: "text", text: "original input" },
    },
  });
  await expect(current.content.locator("pre")).toContainText("重载保留");
  const before = await usage(page);
  for (let count = 0; count < 3; count++) {
    await current.content.getByLabel("草稿").fill("discard this draft");
    const old = await current.content.evaluate(() => (globalThis as any).ctx);
    await invoke(page, "plugin_control", { sessionId: current.sessionId, action: "reload" });
    await expect.poll(() => current.content.isClosed()).toBe(true);
    await expect.poll(() => contents(native).length).toBe(1);
    const content = contents(native)[0]!;
    await expect(content.locator("pre")).toContainText("重载保留");
    const context = await content.evaluate(() => (globalThis as any).ctx);
    expect(context).toMatchObject({ commandId: old.commandId, query: old.query, input: old.input });
    expect(context.sessionId).not.toBe(old.sessionId);
    expect(context.invocationId).not.toBe(old.invocationId);
    await expect(content.getByLabel("草稿")).toHaveValue("");
    await expect(
      invoke(page, "plugin_control", { sessionId: old.sessionId, action: "reload" }),
    ).rejects.toMatchObject({ code: "INVALID_CONTEXT" });
    current = {
      ...current,
      sessionId: context.sessionId,
      invocationId: context.invocationId,
      content,
    };
  }
  expect(await usage(page)).toEqual(before);
});

test("菜单重载独立页面保留展示、位置、尺寸和置顶，旧外壳与内容都关闭", async ({ page, native }) => {
  await install(page, native);
  const original = await open(page, native, "detached");
  await bridge(original.content, "window.setAlwaysOnTop", { value: true });
  const geometry = async (id: string) => {
    const label = `plugin-window-${id}`;
    return {
      position: await invoke(page, "plugin:window|outer_position", { label }),
      size: await invoke(page, "plugin:window|inner_size", { label }),
      topmost: await invoke(page, "plugin:window|is_always_on_top", { label }),
    };
  };
  const before = await geometry(original.sessionId);
  expect(before.topmost).toBe(true);
  const header = shell(native, original.sessionId);
  await header.evaluate((sessionId) => {
    void window.__TAURI_INTERNALS__
      .invoke("plugin_control", { sessionId, action: "reload" })
      .catch(() => {});
  }, original.sessionId);
  await expect.poll(() => original.content.isClosed() && header.isClosed()).toBe(true);
  await expect.poll(() => contents(native).length).toBe(1);
  const current = contents(native)[0]!;
  const context = await current.evaluate(() => (globalThis as any).ctx);
  expect(context.sessionId).not.toBe(original.sessionId);
  const nextHeader = shell(native, context.sessionId);
  await expect(nextHeader.locator("header")).toContainText("查看输入");
  expect(await geometry(context.sessionId)).toEqual(before);
});

test("菜单重载重新转授图片与文件输入，旧授权失效且文件保持只读", async ({ page, native }) => {
  const path = await install(page, native);
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.version = "0.2.0";
  manifest.permissions.push("files:read", "files:write");
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
  const directory = join(native.root, "assets", "clipboard");
  await mkdir(directory, { recursive: true });
  const imagePath = join(directory, "reload-image.png");
  const icon = fileURLToPath(
    new URL("../../../apps/desktop/src-tauri/icons/32x32.png", import.meta.url),
  );
  await cp(icon, imagePath);
  const [imageGrant] = await invoke<Array<{ token: string }>>(page, "paths_inspect", {
    paths: [imagePath],
  });
  await invoke(page, "plugins_run", {
    request: {
      commandId: `${pluginId}:inspect`,
      input: { kind: "image", pathToken: imageGrant!.token },
    },
  });
  let current = contents(native)[0]!;
  await expect(current.locator("pre")).toContainText("assetId");
  const original = await current.evaluate(() => (globalThis as any).ctx);
  await invoke(page, "plugin_control", { sessionId: original.sessionId, action: "reload" });
  await expect.poll(() => current.isClosed()).toBe(true);
  current = contents(native)[0]!;
  const fresh = await current.evaluate(() => (globalThis as any).ctx);
  expect(fresh.input).toMatchObject({
    kind: "image",
    mimeType: "image/png",
    width: 32,
    height: 32,
  });
  expect(fresh.input.assetId).not.toBe(original.input.assetId);
  const bytes = await current.evaluate(async (assetId) => {
    const reply = await (globalThis as any).__SOL_TRANSPORT__.invokeBinary(
      { requestId: "reload-read", method: "assets.read", params: { assetId } },
      new Uint8Array(),
    );
    if (!reply.ok) throw reply.error;
    return Array.from(reply.result);
  }, fresh.input.assetId);
  expect(bytes).toEqual(Array.from(await readFile(icon)));
  expect(await bridge(current, "assets.info", { assetId: original.input.assetId })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await expect
    .poll(() =>
      readFile(join(native.root, "assets", original.input.assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
  const file = join(native.files, "reload.txt");
  await writeFile(file, "reload file input");
  const [fileGrant] = await invoke<Array<{ token: string }>>(page, "paths_inspect", {
    paths: [file],
  });
  await invoke(page, "plugins_run", {
    request: {
      commandId: `${pluginId}:inspect`,
      query: "reload file",
      input: {
        kind: "paths",
        items: [
          {
            kind: "file",
            pathToken: fileGrant!.token,
            name: "fake",
            displayPath: "fake",
            availability: "available",
          },
        ],
      },
    },
  });
  await expect(current.locator("pre")).toContainText("reload file");
  const previous = await current.evaluate(() => (globalThis as any).ctx);
  await invoke(page, "plugin_control", { sessionId: previous.sessionId, action: "reload" });
  await expect.poll(() => current.isClosed()).toBe(true);
  current = contents(native)[0]!;
  const context = await current.evaluate(() => (globalThis as any).ctx);
  const token = context.input.items[0].pathToken;
  expect(context.input.items[0]).toMatchObject({
    kind: "file",
    name: "reload.txt",
  });
  expect(context.input.items[0].displayPath.replace(/^\\\\\?\\/, "")).toBe(file);
  expect(token).not.toBe(previous.input.items[0].pathToken);
  expect(
    await bridge(
      current,
      "files.readText",
      { pathToken: token, relativePath: "" },
      context.invocationId,
    ),
  ).toMatchObject({ ok: true, result: "reload file input" });
  expect(
    await bridge(
      current,
      "files.readText",
      { pathToken: previous.input.items[0].pathToken, relativePath: "" },
      context.invocationId,
    ),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  expect(
    await bridge(
      current,
      "files.writeText",
      { pathToken: token, relativePath: "", text: "overwrite", overwrite: true },
      context.invocationId,
    ),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  expect(await readFile(file, "utf8")).toBe("reload file input");
});

test("菜单重载握手失败保留旧页面和草稿", async ({ page, native }) => {
  await install(page, native);
  const original = await open(page, native);
  await original.content.getByLabel("草稿").fill("keep this draft");
  await original.content.evaluate(() => localStorage.setItem("sol-test-next-ready-delay", "5500"));
  await expect(
    invoke(page, "plugin_control", { sessionId: original.sessionId, action: "reload" }),
  ).rejects.toMatchObject({ code: "TIMEOUT" });
  expect(contents(native)).toEqual([original.content]);
  await expect(original.content.getByLabel("草稿")).toHaveValue("keep this draft");
  expect(await invoke(page, "plugin_session", { sessionId: original.sessionId })).toMatchObject({
    sessionId: original.sessionId,
  });
});

test("菜单配置入口复用独立设置页，宿主设置入口沿用窗口策略", async ({ page, native }) => {
  await install(page, native);
  const original = await open(page, native);
  const before = await usage(page);
  const settings = () =>
    pages(native).filter((view) => view.url().includes(`${pluginId}/dist/settings.html`));
  await page.getByRole("button", { name: "插件设置", exact: true }).click();
  await expect.poll(() => settings().length).toBe(1);
  for (let count = 0; count < 2; count++) {
    await invoke(page, "plugin_control", {
      sessionId: original.sessionId,
      action: "plugin-settings",
    });
    expect(settings()).toHaveLength(1);
  }
  expect(await usage(page)).toEqual(before);
  await invoke(page, "plugin_control", { sessionId: original.sessionId, action: "host-settings" });
  await expect(page.locator("header[data-tauri-drag-region]:visible").first()).toContainText(
    "设置",
  );
  expect(original.content.isClosed()).toBe(false);
});

test("插件内容右键不再弹出宿主菜单", async ({ page, native }) => {
  await install(page, native);
  const original = await open(page, native);
  const before = pages(native).length;
  await original.content.locator("body").click({ button: "right" });
  await page.waitForTimeout(500);
  expect(pages(native).length).toBe(before);
});

test("插件管理配置入口在没有 settingsEntry 时打开本插件 schema 表单", async ({ page, native }) => {
  await install(page, native, 0, false);
  const original = await open(page, native);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  const before = await usage(page);
  await page
    .locator("article")
    .filter({ hasText: "插件测试工具箱" })
    .getByRole("tab", { name: "设置", exact: true })
    .click();
  await expect(page.getByRole("heading", { name: "插件配置", exact: true })).toBeVisible();
  await page.getByLabel("复制前缀").fill("from manager");
  await expect(page.getByRole("button", { name: "保存配置", exact: true })).toHaveCount(0);
  await expect
    .poll(async () => {
      const plugins = await invoke<Array<{ id: string; settings: { values: { prefix: string } } }>>(
        page,
        "plugins_list",
      );
      return plugins.find((plugin) => plugin.id === pluginId)?.settings.values.prefix;
    })
    .toBe("from manager");
  expect(await usage(page)).toEqual(before);
  expect(original.content.isClosed()).toBe(false);
});

test("插件管理配置运行偏好，重启保留，纯 script 隐藏控件", async ({ page, native }) => {
  const path = await install(page, native);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  const card = page.locator("article").filter({ hasText: "插件测试工具箱" });
  await card.getByRole("tab", { name: "设置", exact: true }).click();
  await expect(card.getByRole("heading", { name: "插件行为", exact: true })).toBeVisible();
  await card.getByRole("switch", { name: "跟随启动", exact: true }).click();
  await expect
    .poll(
      async () => (await nativeSettings(page)).value.pluginPreferences[pluginId]?.launchAtStartup,
    )
    .toBe(true);
  await card.getByRole("combobox", { name: "保活时长", exact: true }).click();
  await page.getByRole("option", { name: "不回收", exact: true }).click();
  await expect
    .poll(async () => (await nativeSettings(page)).value.pluginPreferences[pluginId])
    .toMatchObject({ launchAtStartup: true, sessionIdleMinutes: 0 });
  const session = await open(page, native);
  await expect
    .poll(() =>
      page.evaluate(() => Math.round(document.documentElement.getBoundingClientRect().width)),
    )
    .toBe(720);
  await expect(page.getByRole("button", { name: "更多", exact: true })).toHaveCount(0);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  await card.getByRole("tab", { name: "设置", exact: true }).click();
  await card.getByRole("combobox", { name: "保活时长", exact: true }).click();
  await page.getByRole("option", { name: "立即回收", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect
    .poll(
      async () =>
        (await nativeSettings(page)).value.pluginPreferences[pluginId]?.sessionIdleMinutes,
    )
    .toBe("immediate");
  // 切到“立即回收”后，后台嵌入会话可能已按偏好销毁；这里的清理性关闭允许该结果。
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" }).catch(
    (cause) => {
      if ((cause as { code?: string }).code !== "INVALID_CONTEXT") throw cause;
    },
  );
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = "org.sol.script-only";
  manifest.name = "纯脚本";
  manifest.commands = [manifest.commands.at(-1)];
  manifest.permissions = [];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  const host = await native.restart();
  expect((await nativeSettings(host)).value.pluginPreferences[pluginId]).toMatchObject({
    sessionIdleMinutes: "immediate",
    launchAtStartup: true,
  });
  await invoke(host, "commands_run", { commandId: "sol:plugins" });
  await host
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "纯脚本", exact: true })
    .click();
  await expect(host.getByRole("heading", { name: "纯脚本", exact: true })).toBeVisible();
  await expect(
    host.locator("article").filter({ hasText: "纯脚本" }).getByText("插件行为", { exact: true }),
  ).toHaveCount(0);
});

test("不可用行为开关禁用并说明原因，最近启用 UI 改变启动可用性且保留非预设分钟", async ({
  page,
  native,
}) => {
  const path = await install(page, native);
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.version = "0.2.0";
  for (const command of manifest.commands) {
    if (command.type === "ui" && command.presentation === "embedded") {
      command.instance = "multiple";
      command.detachable = false;
    }
  }
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
  await save(page, {}, { sessionIdleMinutes: 2 });
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  const card = page.locator("article").filter({ hasText: "插件测试工具箱" });
  await card.getByRole("tab", { name: "设置", exact: true }).click();
  await expect(card.getByRole("heading", { name: "插件行为", exact: true })).toBeVisible();
  await expect(card.getByRole("switch", { name: "自动分离窗口", exact: true })).toBeDisabled();
  await expect(card.getByRole("switch", { name: "跟随启动", exact: true })).toBeDisabled();
  const autoDetachHelp = card.locator('[aria-label="没有可分离的嵌入 UI 指令。"]');
  await expect(autoDetachHelp).toBeVisible();
  await autoDetachHelp.hover();
  await expect(page.getByRole("tooltip")).toContainText("没有可分离");
  await page.mouse.move(0, 0, { steps: 4 });
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  const startupHelp = card.locator(
    '[aria-label="需要启用的嵌入单实例指令，或最近使用的启用 UI 指令。"]',
  );
  await expect(startupHelp).toBeVisible();
  await startupHelp.hover();
  await expect(page.getByRole("tooltip")).toContainText("最近使用");
  await expect(card.getByRole("combobox", { name: "保活时长" })).toHaveText("2 分钟");
  const session = await open(page, native);
  expect(await invoke(page, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    behaviorAvailability: { autoDetach: false, launchAtStartup: true },
  });
  await invoke(page, "plugin_control", { sessionId: session.sessionId, action: "close" });
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  await expect(card.getByRole("switch", { name: "跟随启动", exact: true })).toBeEnabled();
  await save(page, { commandPreferences: { [`${pluginId}:inspect`]: { enabled: false } } });
  const rows = await invoke<
    Array<{ id: string; behaviorAvailability: { launchAtStartup: boolean } }>
  >(page, "plugins_list");
  expect(rows.find((row) => row.id === pluginId)?.behaviorAvailability.launchAtStartup).toBe(false);
  expect((await nativeSettings(page)).value.pluginPreferences[pluginId]?.sessionIdleMinutes).toBe(
    2,
  );
});

test("自动分离迁移现有草稿并复用调用，仅作用于可分离 embedded", async ({ page, native }) => {
  await install(page, native);
  const session = await open(page, native);
  await session.content.getByRole("textbox", { name: "草稿" }).fill("保留草稿");
  await save(page, {}, { autoDetach: true });
  await expect
    .poll(() => pages(native).some((view) => view.url().includes(`sessionId=${session.sessionId}`)))
    .toBe(true);
  const owner = shell(native, session.sessionId);
  expect(await invoke(owner, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    presentation: "detached",
    pluginId,
  });
  const reused = await open(page, native);
  expect(reused).toMatchObject({
    sessionId: session.sessionId,
    invocationId: session.invocationId,
    reused: true,
  });
  await expect(reused.content.getByRole("textbox", { name: "草稿" })).toHaveValue("保留草稿");
  await invoke(owner, "plugin_control", { sessionId: session.sessionId, action: "close" }).catch(
    (cause) => {
      if (!owner.isClosed()) throw cause;
    },
  );
  await expect.poll(() => session.content.isClosed()).toBe(true);
  const created = await open(page, native);
  expect(
    await invoke(shell(native, created.sessionId), "plugin_session", {
      sessionId: created.sessionId,
    }),
  ).toMatchObject({ presentation: "detached" });
  const fixed = await open(page, native, "other");
  expect(await invoke(page, "plugin_session", { sessionId: fixed.sessionId })).toMatchObject({
    presentation: "embedded",
    detachable: false,
  });
});

test("取消自动分离保留草稿，并关闭自动分离偏好以便继续在主窗口使用", async ({ page, native }) => {
  await install(page, native);
  await save(page, {}, { autoDetach: true });
  const session = await open(page, native);
  await session.content.getByRole("textbox", { name: "草稿" }).fill("自动分离后收回");
  const owner = shell(native, session.sessionId);
  await invoke(owner, "plugin_control", { sessionId: session.sessionId, action: "attach" }).catch(
    (cause) => {
      if (!owner.isClosed()) throw cause;
    },
  );
  await expect.poll(() => owner.isClosed()).toBe(true);
  expect((await nativeSettings(page)).value.pluginPreferences[pluginId]?.autoDetach).toBe(false);
  const reused = await open(page, native);
  expect(reused.sessionId).toBe(session.sessionId);
  await expect(session.content.getByRole("textbox", { name: "草稿" })).toHaveValue(
    "自动分离后收回",
  );
  await page.waitForTimeout(1200); // 经过空闲观察周期，确认不会再次自动分离。
  expect(await invoke(page, "plugin_session", { sessionId: session.sessionId })).toMatchObject({
    presentation: "embedded",
  });
});

test("没有自定义设置页的插件在分离设置的插件管理中打开配置", async ({ page, native }) => {
  const path = await install(page, native);
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  delete manifest.settingsEntry;
  manifest.version = "0.2.0";
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "插件测试工具箱", exact: true })
    .click();
  const newPage = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const settings = await newPage;
  await settings.getByRole("button", { name: "常规", exact: true }).click();
  await invoke(page, "plugins_settings_open", { pluginId });
  await expect(settings.getByRole("button", { name: "插件管理", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await expect(settings.getByRole("textbox", { name: "复制前缀", exact: true })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
});

test("后台销毁不等待活动调用，保留可见独立窗口与 overlay", async ({ page, native }) => {
  await install(page, native);
  await save(page, {}, { sessionIdleMinutes: "immediate" });
  const embedded = await open(page, native);
  await invoke(page, "window_hide");
  await expect.poll(() => embedded.content.isClosed()).toBe(true);
  const detached = await open(page, native, "detached");
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", {
        label: `plugin-window-${detached.sessionId}`,
      }),
    )
    .toBe(true);
  await invoke(page, "window_hide");
  await page.waitForTimeout(1200);
  expect(detached.content.isClosed()).toBe(false);
  const overlay = await open(page, native, "overlay");
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", {
        label: `plugin-window-${overlay.sessionId}`,
      }),
    )
    .toBe(true);
  await bridge(detached.content, "window.hide");
  await expect.poll(() => detached.content.isClosed()).toBe(true);
  expect(overlay.content.isClosed()).toBe(false);
  const minimized = await open(page, native, "detached");
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", {
        label: `plugin-window-${minimized.sessionId}`,
      }),
    )
    .toBe(true);
  await invoke(shell(native, minimized.sessionId), "plugin:window|minimize", {
    label: `plugin-window-${minimized.sessionId}`,
  });
  await page.waitForTimeout(1200);
  // 最小化窗口视为用户保留，不进入空闲回收（docs/04 会话空闲回收）。
  expect(minimized.content.isClosed()).toBe(false);
  expect(overlay.content.isClosed()).toBe(false);
});

test("启动预创建优先最近启用 UI，禁止提前业务，首次打开才建立 invocation 和使用记录", async ({
  page,
  native,
}) => {
  await install(page, native, 1000);
  const recent = await open(page, native, "other");
  await invoke(page, "plugin_control", { sessionId: recent.sessionId, action: "close" });
  const before = (await usage(page)).filter((row) => row.target.startsWith(`${pluginId}:`));
  await save(
    page,
    { pluginSessionIdleMinutes: 0 },
    { launchAtStartup: true, sessionIdleMinutes: "immediate" },
  );
  const host = await native.restart();
  await expect.poll(() => contents(native).length).toBe(1);
  const preload = contents(native)[0]!;
  await expect.poll(() => preload.evaluate(() => typeof (globalThis as any).enters)).toBe("number");
  expect(
    await preload.evaluate(() => ({
      enters: (globalThis as any).enters,
      ctx: (globalThis as any).ctx,
    })),
  ).toEqual({ enters: 0, ctx: null });
  const identity = (await bridge(preload, "host.getInfo")) as { ok: boolean };
  expect(identity.ok).toBe(true);
  for (const method of ["storage.set", "commands.entered", "window.show", "host.capabilities"])
    expect(await bridge(preload, method)).toMatchObject({
      ok: false,
      error: { code: "INVALID_CONTEXT" },
    });
  await invoke(host, "window_hide");
  await host.waitForTimeout(1200);
  expect(preload.isClosed()).toBe(false);
  expect((await usage(host)).filter((row) => row.target.startsWith(`${pluginId}:`))).toEqual(
    before,
  );
  const activated = await open(host, native, "other");
  expect(activated.reused).toBe(true);
  expect(activated.content).toBe(preload);
  expect(
    await activated.content.evaluate(() => ({
      enters: (globalThis as any).enters,
      leaves: (globalThis as any).leaves,
      trigger: (globalThis as any).ctx.trigger,
    })),
  ).toEqual({ enters: 1, leaves: 0, trigger: "launcher" });
  expect((await usage(host)).find((row) => row.target === `${pluginId}:other`)?.useCount).toBe(2);
  expect(
    await bridge(activated.content, "storage.set", { key: "after-open", value: true }),
  ).toMatchObject({ ok: true });
  await save(host, { commandPreferences: { [`${pluginId}:other`]: { enabled: false } } });
  const fallbackHost = await native.restart();
  await expect.poll(() => contents(native).length).toBe(1);
  expect(await open(fallbackHost, native)).toMatchObject({ reused: true });
});

test("内嵌插件 Esc 在停留超时前返回，超时后隐藏", async ({ page, native }) => {
  await install(page, native);
  await save(page, { pluginReturnSeconds: 30 });
  const first = await open(page, native);
  await expect.poll(() => first.content.evaluate(() => document.visibilityState)).toBe("visible");
  await first.content.getByLabel("草稿").focus();
  await first.content.keyboard.press("Escape");
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await save(page, { pluginReturnSeconds: -1 });
  await open(page, native);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await save(page, { pluginReturnSeconds: 0 });
  await open(page, native);
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
  await invoke(page, "window_show");
  await save(page, { pluginReturnSeconds: 1 });
  const second = await open(page, native);
  await expect.poll(() => second.content.evaluate(() => document.visibilityState)).toBe("visible");
  await second.content.getByLabel("草稿").focus();
  await page.waitForTimeout(1100);
  await second.content.keyboard.press("Escape");
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
});

test("完成策略和 Esc 保留失败、独立页、插件弹层与 IME", async ({ page, native }) => {
  await install(page, native);
  const retained = await open(page, native);
  expect(await complete(retained)).toMatchObject({ ok: true });
  await page.waitForTimeout(300);
  expect(retained.content.isClosed()).toBe(false);
  await expect
    .poll(() => retained.content.evaluate(() => document.visibilityState))
    .toBe("visible");
  await invoke(page, "plugin_control", { sessionId: retained.sessionId, action: "close" });
  const failed = await open(page, native, "other");
  await expect.poll(() => failed.content.evaluate(() => document.visibilityState)).toBe("visible");
  const failedReply = await bridge(
    failed.content,
    "commands.fail",
    { error: { code: "IO_ERROR", message: "脱敏错误" } },
    failed.invocationId,
  );
  expect(failedReply, JSON.stringify(failedReply)).toMatchObject({ ok: true });
  // 宿主用系统通知展示失败原因，原生 e2e 无法观察通知；这里断言页面保留即可。
  expect(failed.content.isClosed()).toBe(false);
  await failed.content.evaluate(() => {
    document.addEventListener(
      "keydown",
      ((globalThis as any).consume = (event: KeyboardEvent) => event.preventDefault()),
    );
  });
  await failed.content.mouse.click(10, 10);
  await failed.content.keyboard.press("Escape");
  expect(failed.content.isClosed()).toBe(false);
  await failed.content.evaluate(() => {
    document.removeEventListener("keydown", (globalThis as any).consume);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", isComposing: true }));
  });
  expect(failed.content.isClosed()).toBe(false);
  await failed.content.keyboard.press("Escape");
  // embedded 的 Esc 隐藏内容页并返回搜索，会话保留给空闲回收。
  expect(failed.content.isClosed()).toBe(false);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
  await save(page, { pluginReturnSeconds: 0, returnToSearch: "never" });
  // 复用未完成的会话。
  const hidden = await open(page, native, "other");
  await expect.poll(() => hidden.content.evaluate(() => document.visibilityState)).toBe("visible");
  await hidden.content.mouse.click(10, 10);
  await hidden.content.keyboard.press("Escape");
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
  expect(hidden.content.isClosed()).toBe(false);
  const detached = await open(page, native, "detached");
  expect(await complete(detached)).toMatchObject({ ok: true });
  await page.waitForTimeout(300);
  expect(detached.content.isClosed()).toBe(false);
  await save(page, { returnToSearch: "immediate" });
  const immediate = await open(page, native);
  await invoke(page, "window_hide");
  // Plan 1 起 embedded 返回搜索只隐藏页面，页面销毁交给空闲回收计时。
  expect(immediate.content.isClosed()).toBe(false);
  expect(detached.content.isClosed()).toBe(false);
});

test("分离页面按 Esc 保留窗口、会话与草稿，显式关闭仍生效", async ({ page, native }) => {
  await install(page, native);
  const detached = await open(page, native, "detached");
  const draft = detached.content.getByLabel("草稿");
  const label = `plugin-window-${detached.sessionId}`;
  const minimized = () => invoke<boolean>(page, "plugin:window|is_minimized", { label });
  await draft.fill("分离 Esc 保留");
  await draft.focus();
  await detached.content.waitForTimeout(3100);
  await detached.content.keyboard.press("Escape");
  await expect.poll(minimized).toBe(true);
  expect(detached.content.isClosed()).toBe(false);
  const header = shell(native, detached.sessionId);
  expect(await open(page, native, "detached")).toMatchObject({
    sessionId: detached.sessionId,
    reused: true,
  });
  await expect.poll(minimized).toBe(false);
  await expect(draft).toHaveValue("分离 Esc 保留");
  expect(await invoke(header, "plugin_session", { sessionId: detached.sessionId })).toMatchObject({
    sessionId: detached.sessionId,
    presentation: "detached",
  });
  await header.locator("header").click();
  await header.waitForTimeout(3100);
  await header.keyboard.press("Escape");
  await expect.poll(minimized).toBe(true);
  expect(header.isClosed()).toBe(false);
  expect(detached.content.isClosed()).toBe(false);
  // 显式关闭入口仍然生效；关闭会销毁外壳页面，允许 CDP 在响应前断开。
  await invoke(header, "plugin_control", { sessionId: detached.sessionId, action: "close" }).catch(
    (cause) => {
      if (!header.isClosed() && !detached.content.isClosed()) throw cause;
    },
  );
  await expect.poll(() => detached.content.isClosed()).toBe(true);
});

test("每插件 0 关闭回收，真实分钟自定义覆盖全局并沿用已累计空闲时间", async ({ page, native }) => {
  test.setTimeout(120_000);
  await install(page, native);
  await save(
    page,
    { returnToSearch: "never", pluginSessionIdleMinutes: 1 },
    { sessionIdleMinutes: 0 },
  );
  const idle = await open(page, native);
  expect(await complete(idle)).toMatchObject({ ok: true });
  await invoke(page, "window_hide");
  await expect.poll(() => invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
  const deadline = Date.now() + 66_000;
  while (Date.now() < deadline) {
    await page.waitForTimeout(5000);
    if (idle.content.isClosed()) {
      const settings = (await nativeSettings(page)).value;
      throw new Error(
        `关闭回收的页面被提前销毁：${JSON.stringify({
          preference: settings.pluginPreferences[pluginId],
          globalMinutes: settings.pluginSessionIdleMinutes,
          session: await invoke(page, "plugin_session", { sessionId: idle.sessionId }).catch(
            (cause) => cause,
          ),
        })}`,
      );
    }
  }
  expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
  await save(page, { pluginSessionIdleMinutes: 10 }, { sessionIdleMinutes: 1 });
  expect(await invoke(page, "plugin:window|is_visible", { label: "main" })).toBe(false);
  await expect.poll(() => idle.content.isClosed()).toBe(true);
});

test("保留卸载保存偏好，清除确认失败保留日志，重启恢复且不丢其他设置", async ({ page, native }) => {
  const path = await install(page, native);
  await save(page, { placeholder: "保留其他设置" }, { sessionIdleMinutes: 2 });
  const preserved = (await nativeSettings(page)).value.pluginPreferences[pluginId];
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  expect((await nativeSettings(page)).value.pluginPreferences[pluginId]).toEqual(preserved);
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["screen:capture"] });
  const before = await nativeSettings(page);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  db.exec(
    "CREATE TRIGGER reject_preference_confirm BEFORE DELETE ON config_write_journal WHEN OLD.item_key='settings' BEGIN SELECT RAISE(ABORT,'test'); END",
  );
  try {
    await expect(
      invoke(page, "plugins_uninstall", { pluginId, removeData: true }),
    ).rejects.toMatchObject({ code: "IO_ERROR" });
    expect((await nativeSettings(page)).value.pluginPreferences[pluginId]).toEqual(preserved);
    expect(
      JSON.parse(
        await readFile(join(native.root, "data/settings", `.${pluginId}.uninstall`), "utf8"),
      ),
    ).toMatchObject({ removeData: true });
    expect(
      db.prepare("SELECT item_key FROM config_write_journal WHERE item_key='settings'").get(),
    ).toBeDefined();
    await native.terminate();
    db.exec("DROP TRIGGER reject_preference_confirm");
  } finally {
    db.close();
  }
  const host = await native.restart();
  expect(await nativeSettings(host)).toMatchObject({
    revision: before.revision + 1,
    value: { placeholder: "保留其他设置", pluginPreferences: {} },
  });
  await expect(
    readFile(join(native.root, "data/settings", `.${pluginId}.uninstall`)),
  ).rejects.toMatchObject({ code: "ENOENT" });
  const stale = { ...before.value, theme: "dark" };
  await expect(
    invoke(host, "settings_save", { request: { value: stale, expectedRevision: before.revision } }),
  ).rejects.toMatchObject({ code: "settings_conflict" });
  expect((await nativeSettings(host)).value.pluginPreferences[pluginId]).toBeUndefined();
  const reinstall = await invoke<{ token: string }>(host, "plugins_prepare", { path });
  await invoke(host, "plugins_install", {
    token: reinstall.token,
    permissions: ["screen:capture"],
  });
  await save(host, {}, { sessionIdleMinutes: 1 });
  const release = await lockConfiguration(native.root, join(native.root, "settings.json"));
  try {
    await expect(
      invoke(host, "plugins_uninstall", { pluginId, removeData: true }),
    ).rejects.toMatchObject({ code: "IO_ERROR" });
  } finally {
    await release();
  }
  await invoke(host, "plugins_uninstall", { pluginId, removeData: true });
  expect((await nativeSettings(host)).value.pluginPreferences[pluginId]).toBeUndefined();
});

test("卸载先恢复已有宿主设置及原生副作用，再只递增一次清除偏好", async ({ page, native }) => {
  await install(page, native);
  await save(page, {}, { sessionIdleMinutes: 1 });
  const before = await nativeSettings(page);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.exec(
      "CREATE TRIGGER reject_pending_settings BEFORE DELETE ON config_write_journal WHEN OLD.item_key='settings' BEGIN SELECT RAISE(ABORT,'test'); END",
    );
    await expect(
      invoke(page, "settings_save", {
        request: {
          value: { ...before.value, theme: "dark", alwaysOnTop: true },
          expectedRevision: before.revision,
        },
      }),
    ).rejects.toMatchObject({ code: "settings_io" });
    expect((await nativeSettings(page)).revision).toBe(before.revision);
    db.exec("DROP TRIGGER reject_pending_settings");
    await invoke(page, "plugins_uninstall", { pluginId, removeData: true });
    expect(await nativeSettings(page)).toMatchObject({
      revision: before.revision + 2,
      value: { theme: "dark", alwaysOnTop: true, pluginPreferences: {} },
    });
    expect(await invoke(page, "plugin:window|is_always_on_top", { label: "main" })).toBe(true);
    expect(JSON.parse(await readFile(join(native.root, "settings.json"), "utf8"))).toMatchObject({
      revision: before.revision + 2,
    });
    expect(
      db.prepare("SELECT item_key FROM config_write_journal WHERE item_key='settings'").get(),
    ).toBeUndefined();
  } finally {
    db.close();
  }
});
