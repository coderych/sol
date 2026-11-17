import type { JsonObject, PluginMarketSnapshot, PluginSummary } from "@sol/core";
import { test, expect, calls } from "../support/browser-host";
import { openSettings } from "../support/ui";

const installedPlugin: PluginSummary = {
  id: "com.sol.installed",
  name: "本地工具",
  description: "已经安装的工具插件",
  version: "0.1.0",
  enabled: true,
  permissions: ["clipboard:write"],
  iconUrl: "/app-icon.png",
  official: false,
  behaviorAvailability: { autoDetach: false, launchAtStartup: false },
  commands: [
    {
      id: "com.sol.installed:run",
      pluginId: "com.sol.installed",
      name: "运行工具",
      type: "script",
      role: null,
      variantId: null,
      matches: [{ type: "keyword", value: "tool" }],
    },
    {
      id: "com.sol.installed:inspect",
      pluginId: "com.sol.installed",
      name: "查看输入",
      type: "ui",
      role: null,
      variantId: null,
      matches: [{ type: "keyword", value: "inspect" }, { type: "text" }, { type: "image" }],
    },
    {
      id: "com.sol.installed:search",
      pluginId: "com.sol.installed",
      name: "搜索文本",
      type: "script",
      role: "text-search",
      variantId: null,
      matches: [{ type: "keyword", value: "search" }, { type: "text" }],
    },
  ],
  settingsSchema: {
    type: "object",
    required: ["prefix"],
    properties: {
      prefix: { type: "string", title: "复制前缀", description: "添加在复制内容前的文字。" },
      display: {
        type: "string",
        title: "展示方式",
        enum: ["简洁", "详细"],
        description: "选择结果的展示方式。",
      },
      notify: { type: "boolean", title: "完成后通知", description: "指令完成后显示通知。" },
      demoSecret: {
        type: "string",
        title: "演示密钥",
        writeOnly: true,
        "x-sol-secret": true,
        description: "演示密钥的特殊说明。",
      },
      connection: {
        type: "object",
        title: "服务连接",
        properties: {
          endpoint: { type: "string", title: "服务地址", description: "用于连接工具的服务。" },
          timeout: { type: "integer", title: "请求超时（秒）", minimum: 1, maximum: 60 },
        },
      },
      templates: {
        type: "array",
        title: "常用短语",
        description: "保存常用的复制内容。",
        items: { type: "string" },
      },
    },
  },
  settings: {
    revision: 0,
    values: {
      prefix: "",
      display: "简洁",
      notify: false,
      connection: { endpoint: "https://example.com", timeout: 15 },
      templates: ["已完成"],
    },
  },
  settingsEntry: null,
};
const market: PluginMarketSnapshot = {
  sources: [{ sourceId: "local", refreshedAt: 1, error: null }],
  plugins: [
    ["com.sol.sdk-demo", "SDK 能力演示", "演示插件的输入、设置与宿主能力。"],
    ["com.sol.developer-tools", "开发者工具", "创建、检查和调试插件项目。"],
  ].map(([id, name, description]) => ({
    id: id!,
    name: name!,
    description: description!,
    version: "1.0.0",
    offers: [
      {
        offerId: id!,
        sourceId: "local",
        version: "1.0.0",
        url: "plugin.zip",
        sha256: "a".repeat(64),
      },
    ],
  })),
};

test.beforeEach(async ({ page }) => {
  await page.evaluate(
    ({ marketJson, pluginJson }) => {
      const market = JSON.parse(marketJson) as PluginMarketSnapshot;
      const installedPlugin = JSON.parse(pluginJson) as PluginSummary;
      const state = window.__SOL_E2E__.state;
      state.settings.value.theme = "dark";
      state.settings.value.pluginSources = [
        { id: "local", name: "本地市场", kind: "directory", url: "C:/market", enabled: true },
      ];
      window.__SOL_E2E__.emit("settings:changed", state.settings);
      const original = window.__TAURI_INTERNALS__.invoke;
      const secrets = new Map<string, string>();
      window.__TAURI_INTERNALS__.invoke = async (command, args = {}) => {
        if (command === "plugins_list") return [structuredClone(installedPlugin)] as never;
        if (command === "plugins_secret") {
          const field = String(args.field);
          if (args.action === "has") return secrets.has(field) as never;
          state.calls.push({ command, args });
          if (args.action === "set") secrets.set(field, String(args.value));
          else secrets.delete(field);
          installedPlugin.settings.revision++;
          return structuredClone(installedPlugin.settings) as never;
        }
        if (command === "plugins_settings_save") {
          state.calls.push({ command, args });
          const failure = state.failNext[command];
          delete state.failNext[command];
          if (failure) throw failure;
          if (args.expectedRevision !== installedPlugin.settings.revision) {
            throw { code: "CONFLICT", message: "插件配置已变更，请重新读取" };
          }
          installedPlugin.settings = {
            revision: installedPlugin.settings.revision + 1,
            values: structuredClone(args.values as JsonObject),
          };
          return structuredClone(installedPlugin.settings) as never;
        }
        if (command === "plugins_market") return structuredClone(market) as never;
        if (command === "plugins_pick") {
          state.calls.push({ command, args });
          return null as never;
        }
        if (command === "plugins_market_prepare") {
          state.calls.push({ command, args });
          const plugin = market.plugins.find(
            (plugin) => plugin.offers[0]!.offerId === args.offerId,
          )!;
          return {
            token: plugin.id,
            id: plugin.id,
            name: plugin.name,
            version: plugin.version,
            permissions: [],
            scopes: null,
            digest: plugin.offers[0]!.sha256,
            source: state.settings.value.pluginSources[0],
          } as never;
        }
        if (command === "plugins_discard") {
          state.calls.push({ command, args });
          return undefined as never;
        }
        return original(command, args);
      };
    },
    { marketJson: JSON.stringify(market), pluginJson: JSON.stringify(installedPlugin) },
  );
  await openSettings(page);
  await page
    .getByRole("navigation", { name: "设置", exact: true })
    .getByRole("button", { name: "插件管理", exact: true })
    .click();
});

test("市场列表常驻，搜索切换详情，安装预览保持选中插件", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const first = list.getByRole("button", { name: /SDK 能力演示/ });
  const second = list.getByRole("button", { name: /开发者工具/ });
  const title = page.getByRole("heading", { level: 2 });
  await first.click();
  await expect(first).toHaveAttribute("aria-current", "true");
  await expect(title).toHaveText("SDK 能力演示");
  const a = await first.boundingBox();
  const b = await second.boundingBox();
  const detail = await title.boundingBox();
  expect(Math.abs(a!.x - b!.x)).toBeLessThan(1);
  expect(b!.y).toBeGreaterThanOrEqual(a!.y + a!.height);
  expect(detail!.x).toBeGreaterThan(a!.x + a!.width);
  await second.click();
  await expect(second).toHaveAttribute("aria-current", "true");
  await expect(first).toBeVisible();
  await expect(list.getByRole("region", { name: "已安装", exact: true })).toBeVisible();
  await expect(list.getByRole("region", { name: "可安装", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "插件市场", exact: true })).toHaveCount(0);
  await expect(title).toHaveText("开发者工具");
  await expect(page.getByRole("tab", { name: "描述", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.getByRole("tab", { name: "版本与来源", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "版本与来源", exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "描述", exact: true }).click();
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("market-reference-dark.png") });

  const search = page.getByRole("textbox", { name: "搜索插件", exact: true });
  await search.fill("no-match");
  await expect(title).toHaveCount(0);
  await expect(second).toHaveCount(0);
  await search.fill("sdk-demo");
  await expect(first).toHaveAttribute("aria-current", "true");
  await expect(title).toHaveText("SDK 能力演示");
  await page.getByRole("button", { name: "检查安装", exact: true }).click();
  await expect(page.getByText("SHA-256: " + "a".repeat(64), { exact: true })).toBeVisible();
  expect((await calls(page, "plugins_market_prepare"))[0]!.args.offerId).toBe("com.sol.sdk-demo");
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await expect(title).toHaveText("SDK 能力演示");
  await expect(first).toHaveAttribute("aria-current", "true");
});

test("窄窗口上下排列，键盘选择插件且详情不横向溢出", async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 760 });
  await page.evaluate(() => {
    document.documentElement.style.width = "700px";
  });
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const second = list.getByRole("button", { name: /开发者工具/ });
  await second.focus();
  await page.keyboard.press("Enter");
  await expect(second).toHaveAttribute("aria-current", "true");
  const detail = await page
    .getByRole("heading", { name: "开发者工具", exact: true, level: 2 })
    .boundingBox();
  const bounds = await list.boundingBox();
  expect(detail!.y).toBeGreaterThanOrEqual(bounds!.y + bounds!.height);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(700);
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("market-reference-narrow.png") });
});

test("详情横线标签切换内容，设置自动保存且支持键盘导航", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  const description = page.getByRole("tab", { name: "描述", exact: true });
  await expect(
    page.getByRole("tablist", { name: "插件详情", exact: true }).getByRole("tab"),
  ).toHaveText(["描述", "指令", "设置", "权限"]);
  await expect(description).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("已经安装的工具插件", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "指令", exact: true }).click();
  await expect(page.getByRole("switch", { name: "启用 运行工具", exact: true })).toBeVisible();
  await expect(page.getByText("已经安装的工具插件", { exact: true })).toBeHidden();
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-commands.png") });
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  const prefix = page.getByRole("textbox", { name: "复制前缀", exact: true });
  await expect(prefix).toHaveValue("");
  await expect(prefix).toHaveAttribute("aria-required", "true");
  await prefix.fill("保留草稿");
  await page.getByRole("combobox", { name: "展示方式", exact: true }).click();
  await page.getByRole("option", { name: "详细", exact: true }).click();
  await page.getByRole("switch", { name: "完成后通知", exact: true }).click();
  await page.getByLabel("服务地址", { exact: true }).fill("https://tools.example.com");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({
      prefix: "保留草稿",
      display: "详细",
      notify: true,
      connection: { endpoint: "https://tools.example.com", timeout: 15 },
    });
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-settings.png") });
  await description.click();
  await expect(prefix).toBeHidden();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  await expect(prefix).toHaveValue("保留草稿");
  await expect(page.getByRole("combobox", { name: "展示方式", exact: true })).toContainText("详细");
  await expect(page.getByRole("switch", { name: "完成后通知", exact: true })).toBeChecked();
  await expect(page.getByLabel("服务地址", { exact: true })).toHaveValue(
    "https://tools.example.com",
  );
  await page.getByRole("tab", { name: "设置", exact: true }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("tab", { name: "权限", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(page.getByText("clipboard:write", { exact: true })).toBeVisible();
  await description.click();
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-detail-tabs.png") });
});

test("配置自动保存，数组增删和嵌套设置持续保存且没有保存按钮", async ({ page }) => {
  await page.setViewportSize({ width: 1080, height: 1280 });
  await page.evaluate(() => {
    document.documentElement.style.width = "1080px";
    document.documentElement.style.height = "1280px";
  });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "本地工具", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  const prefix = page.getByRole("textbox", { name: "复制前缀", exact: true });
  await expect(page.getByRole("button", { name: "保存配置", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "取消", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "打开独立设置页", exact: true })).toHaveCount(0);
  await prefix.fill("保存后的前缀");
  const phrases = page.getByRole("group", { name: "常用短语", exact: true });
  await phrases.getByRole("button", { name: "添加项目", exact: true }).click();
  await phrases.getByRole("textbox", { name: "第 2 项", exact: true }).fill("请稍候");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({ prefix: "保存后的前缀", templates: ["已完成", "请稍候"] });
  await expect(prefix).toBeVisible();
  await expect(prefix).toHaveValue("保存后的前缀");
  await prefix.fill("再次保存");
  await phrases.getByRole("button", { name: "删除项目", exact: true }).last().click();
  await expect(phrases.getByRole("textbox")).toHaveCount(1);
  const timeout = page.getByRole("spinbutton", { name: "请求超时（秒）", exact: true });
  await expect(timeout).toHaveAttribute("min", "1");
  await expect(timeout).toHaveAttribute("max", "60");
  await timeout.fill("30");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({ prefix: "再次保存", templates: ["已完成"], connection: { timeout: 30 } });
  await expect(page.locator("[data-plugin-settings]").getByRole("status")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "插件行为", exact: true })).toBeVisible();
  await expect(page.locator("[data-plugin-settings] details")).toHaveCount(0);
  await expect(page.getByRole("switch", { name: "退出即结束", exact: true })).toBeVisible();
  await page.locator('[data-slot="scroll-area-viewport"]').evaluateAll((elements) => {
    for (const element of elements) element.scrollTop = 0;
  });
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-settings-refactored.png") });
});

test("演示密钥只有密码框，自动保存与移除且普通配置共享最新版本", async ({ page }) => {
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "本地工具", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  const input = page.getByLabel("演示密钥", { exact: true });
  await expect(input).toHaveAttribute("type", "password");
  await expect(page.getByRole("button", { name: "保存密钥", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "删除密钥", exact: true })).toHaveCount(0);
  await expect(page.getByText("演示密钥的特殊说明。", { exact: true })).toHaveCount(0);
  await expect(page.locator("[data-plugin-settings]").getByRole("status")).toHaveCount(0);
  await input.fill("demo-key");
  await expect
    .poll(async () => (await calls(page, "plugins_secret")).at(-1)?.args)
    .toMatchObject({ action: "set", field: "demoSecret", value: "demo-key" });
  await expect(input).toHaveValue("demo-key");
  await page.getByRole("textbox", { name: "复制前缀", exact: true }).fill("密钥保存后继续编辑");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args)
    .toMatchObject({ expectedRevision: 1, values: { prefix: "密钥保存后继续编辑" } });
  expect((await calls(page, "plugins_settings_save"))[0]!.args.values).not.toHaveProperty(
    "demoSecret",
  );
  await input.fill("");
  await expect
    .poll(async () => (await calls(page, "plugins_secret")).at(-1)?.args)
    .toMatchObject({ action: "remove", field: "demoSecret" });
  await page.locator('[data-slot="scroll-area-viewport"]').evaluateAll((elements) => {
    for (const element of elements) element.scrollTop = 0;
  });
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-secret-settings.png") });
});

test("配置自动保存失败保留输入，重试成功后保持表单", async ({ page }) => {
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "本地工具", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  await page.evaluate(() => {
    window.__SOL_E2E__.state.failNext.plugins_settings_save = {
      code: "settings_io",
      message: "配置写入失败",
    };
  });
  const prefix = page.getByRole("textbox", { name: "复制前缀", exact: true });
  await prefix.fill("保留失败草稿");
  await expect(page.getByRole("alert")).toContainText("配置写入失败");
  await expect(prefix).toHaveValue("保留失败草稿");
  await expect(prefix).toBeEnabled();
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(prefix).toHaveValue("保留失败草稿");
});

test("其他页面更新配置时保留本地草稿，重新读取后恢复编辑", async ({ page }) => {
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "本地工具", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  const prefix = page.getByRole("textbox", { name: "复制前缀", exact: true });
  await page.clock.install();
  await prefix.fill("本地草稿");
  await page.evaluate(() => {
    const original = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async <T>(
      command: string,
      args: Record<string, unknown> = {},
    ) => {
      const result = await original<T>(command, args);
      if (command === "plugins_list") {
        const plugins = result as PluginSummary[];
        plugins[0]!.settings.revision = 1;
        plugins[0]!.settings.values.prefix = "其他页面的值";
      }
      return result;
    };
    window.__SOL_E2E__.emit("plugins:changed");
  });
  await expect(page.getByRole("alert")).toContainText("普通配置已在其他页面更改");
  await expect(prefix).toHaveValue("本地草稿");
  await page.clock.runFor(400);
  await page.getByRole("button", { name: "重新读取", exact: true }).click();
  await expect(prefix).toHaveValue("其他页面的值");
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await calls(page, "plugins_settings_save")).toHaveLength(0);
});

test("保存中继续编辑不会回退输入，后续更改使用最新版本自动保存", async ({ page }) => {
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "本地工具", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  await page.evaluate(() => {
    const original = window.__TAURI_INTERNALS__.invoke;
    let held = false;
    window.__TAURI_INTERNALS__.invoke = async <T>(
      command: string,
      args: Record<string, unknown> = {},
    ) => {
      const result = await original<T>(command, args);
      if (command === "plugins_settings_save" && !held) {
        held = true;
        await new Promise<void>((resolve) => {
          (window as typeof window & { releasePluginSave: () => void }).releasePluginSave = resolve;
        });
      }
      return result;
    };
  });
  const prefix = page.getByRole("textbox", { name: "复制前缀", exact: true });
  await prefix.fill("第一次");
  await expect.poll(async () => (await calls(page, "plugins_settings_save")).length).toBe(1);
  await expect(prefix).toBeEnabled();
  await prefix.fill("连续编辑的新值");
  await page.evaluate(() =>
    (window as typeof window & { releasePluginSave: () => void }).releasePluginSave(),
  );
  await expect(prefix).toHaveValue("连续编辑的新值");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({ prefix: "连续编辑的新值" });
  expect((await calls(page, "plugins_settings_save"))[1]!.args.expectedRevision).toBe(1);
});

test("添加菜单保留两种导入方式，分组无需切换页面", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "本地工具", exact: true, level: 2 }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "安装插件包", exact: true })).toHaveCount(0);
  const add = page.getByRole("button", { name: "添加插件", exact: true });
  await add.click();
  await expect(page.getByRole("menuitem")).toHaveCount(2);
  await page.evaluate(() => {
    window.__SOL_E2E__.state.settings.value.theme = "light";
    window.__SOL_E2E__.emit("settings:changed", window.__SOL_E2E__.state.settings);
  });
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-groups-light.png") });
  await page.getByRole("menuitem", { name: "安装插件包", exact: true }).click();
  await expect(add).toBeEnabled();
  expect((await calls(page, "plugins_pick"))[0]!.args.directory).toBe(false);
  await add.focus();
  await page.keyboard.press("ArrowDown");
  await page.getByRole("menuitem", { name: "导入构建目录", exact: true }).click();
  await expect(add).toBeEnabled();
  expect((await calls(page, "plugins_pick"))[1]!.args.directory).toBe(true);
});

test("来源卡片显示状态，展开编辑、停用和移除即时保存", async ({ page }) => {
  await page.getByRole("button", { name: "管理插件源", exact: true }).click();
  await expect(page.getByRole("heading", { name: "插件源", exact: true })).toBeVisible();
  await expect(page.getByText("已读取", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "编辑 本地市场", exact: true }).click();
  const address = page.getByRole("textbox", { name: "来源地址", exact: true });
  await address.fill("C:/updated-market");
  await address.press("Tab");
  await expect
    .poll(
      async () =>
        await page.evaluate(() => window.__SOL_E2E__.state.settings.value.pluginSources[0]!.url),
    )
    .toBe("C:/updated-market");
  await page.getByRole("switch", { name: "启用来源", exact: true }).click();
  await expect(page.getByText("已停用", { exact: true })).toBeVisible();
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("plugin-sources.png") });
  await page.getByRole("button", { name: "移除来源", exact: true }).click();
  await expect
    .poll(
      async () =>
        await page.evaluate(() => window.__SOL_E2E__.state.settings.value.pluginSources.length),
    )
    .toBe(0);
  await expect(page.getByText("添加插件源后，即可浏览和安装插件。", { exact: true })).toBeVisible();
});
