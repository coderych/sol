import type { JsonObject, PluginMarketSnapshot, PluginSummary } from "@sol/core";
import { test, expect, calls } from "../support/browser-host";
import { openSettings } from "../support/ui";

const installedPlugin: PluginSummary = {
  id: "com.sol.installed",
  name: "本地工具",
  description: "已经安装的工具插件",
  version: "0.1.0",
  changelog: "已安装版本说明",
  enabled: true,
  permissions: ["clipboard:write"],
  iconUrl: "/app-icon.png",
  source: "local",
  behaviorAvailability: { autoDetach: false, launchAtStartup: false },
  commands: [
    {
      id: "com.sol.installed:run",
      pluginId: "com.sol.installed",
      name: "运行工具",
      type: "script",
      variantId: null,
      iconUrl:
        "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Ccircle cx='8' cy='8' r='7' fill='%23ea4335'/%3E%3C/svg%3E",
      matches: [
        { type: "keyword", value: "tool" },
        { type: "keyword", value: "tool", mode: "fuzzy" },
      ],
    },
    {
      id: "com.sol.installed:inspect",
      pluginId: "com.sol.installed",
      name: "查看输入",
      type: "ui",
      variantId: null,
      iconUrl: "/app-icon.png",
      matches: [{ type: "keyword", value: "inspect" }, { type: "text" }, { type: "image" }],
    },
    {
      id: "com.sol.installed:search",
      pluginId: "com.sol.installed",
      name: "搜索文本",
      type: "script",
      variantId: null,
      matches: [{ type: "keyword", value: "search" }, { type: "text" }],
    },
  ],
  settingsForm: {
    fields: [
      {
        key: "prefix",
        type: "input",
        label: "复制前缀",
        description: "添加在复制内容前的文字。",
        required: true,
      },
      {
        key: "display",
        type: "select",
        label: "展示方式",
        description: "选择结果的展示方式。",
        options: [
          { label: "简洁", value: "简洁" },
          { label: "详细", value: "详细" },
        ],
      },
      { key: "notify", type: "boolean", label: "完成后通知", description: "指令完成后显示通知。" },
      { key: "demoSecret", type: "password", label: "演示密钥" },
      {
        key: "connection",
        type: "object",
        label: "服务连接",
        fields: [
          {
            key: "endpoint",
            type: "input",
            label: "服务地址",
            description: "用于连接工具的服务。",
          },
          {
            key: "timeout",
            type: "integer",
            label: "请求超时（秒）",
            min: 1,
            max: 60,
          },
        ],
      },
      {
        key: "templates",
        type: "list",
        label: "常用短语",
        description: "保存常用的复制内容。",
        item: { fields: [{ key: "value", type: "input", label: "常用短语" }] },
      },
    ],
  },
  settings: {
    revision: 0,
    values: {
      prefix: "",
      display: "简洁",
      notify: false,
      connection: { endpoint: "https://example.com", timeout: 15 },
      templates: [{ id: "item-1", value: "已完成" }],
    },
  },
  settingsEntry: null,
};
const market: PluginMarketSnapshot = {
  sources: [{ sourceId: "local", refreshedAt: 1, error: null, incompatible: 0 }],
  plugins: [
    ["com.sol.sdk-demo", "SDK 能力演示", "演示插件的输入、设置与宿主能力。"],
    ["com.sol.market-two", "市场工具", "另一个可安装插件。"],
  ].map(([id, name, description]) => ({
    id: id!,
    name: name!,
    description: description!,
    icon: id === "com.sol.market-two" ? "/app-icon.png" : undefined,
    version: "1.0.0",
    offers: [
      {
        offerId: id!,
        sourceId: "local",
        version: "1.0.0",
        url: "plugin.zip",
        sha256: "a".repeat(64),
        changelog: `${name!} 的更新说明`,
      },
    ],
  })),
};
market.plugins.push({
  id: "com.sol.installed",
  name: "本地工具",
  description: "已经安装的工具插件",
  version: "0.2.0",
  offers: [
    {
      offerId: "com.sol.installed-0.2.0",
      sourceId: "local",
      version: "0.2.0",
      url: "plugin.zip",
      sha256: "a".repeat(64),
      changelog: "0.2.0 更新说明",
    },
    {
      offerId: "com.sol.installed-0.1.0",
      sourceId: "local",
      version: "0.1.0",
      url: "plugin.zip",
      sha256: "a".repeat(64),
      changelog: "0.1.0 更新说明",
    },
  ],
});
market.plugins[1]!.offers.push({
  offerId: "com.sol.market-two-0.9.0",
  sourceId: "local",
  version: "0.9.0",
  url: "older.zip",
  sha256: "b".repeat(64),
});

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
        if (command === "plugins_list")
          return [
            structuredClone(installedPlugin),
            {
              id: "com.sol.installed.two",
              name: "第二工具",
              description: "另一个已安装插件",
              version: "0.1.0",
              changelog: "第二工具更新说明",
              enabled: true,
              permissions: [],
              iconUrl: "/app-icon.png",
              source: "local",
              behaviorAvailability: { autoDetach: false, launchAtStartup: false },
              commands: [],
              settingsForm: { fields: [] },
              settings: { revision: 0, values: {} },
              settingsEntry: null,
            },
          ] as never;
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
          const plugin = market.plugins.find((plugin) =>
            plugin.offers.some((offer) => offer.offerId === args.offerId),
          )!;
          const offer = plugin.offers.find((offer) => offer.offerId === args.offerId)!;
          return {
            token: plugin.id,
            id: plugin.id,
            name: plugin.name,
            version: offer.version,
            permissions: [],
            scopes: null,
            digest: offer.sha256,
            source: state.settings.value.pluginSources[0],
          } as never;
        }
        if (command === "plugins_discard") {
          state.calls.push({ command, args });
          return undefined as never;
        }
        if (command === "plugins_enable") {
          state.calls.push({ command, args });
          installedPlugin.enabled = Boolean(args.enabled);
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

test("插件侧栏搜索左右间距为 12px", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const input = list.getByPlaceholder("搜索插件", { exact: true });
  const gear = list.getByRole("button", { name: "插件配置", exact: true });
  const row = list.getByRole("button", { name: "本地工具", exact: true });
  const header = list
    .getByRole("region", { name: "已安装", exact: true })
    .getByRole("heading", { name: "已安装", exact: true });
  const icon = row.locator("img");
  const [listBox, inputBox, gearBox, headerBox, iconBox] = await Promise.all([
    list.boundingBox(),
    input.boundingBox(),
    gear.boundingBox(),
    header.boundingBox(),
    icon.boundingBox(),
  ]);
  // 搜索框与齿轮左右留白对称，分组标题与条目图标保持对齐。
  expect(Math.abs(inputBox!.x - (listBox!.x + 12))).toBeLessThanOrEqual(2);
  expect(
    Math.abs(gearBox!.x + gearBox!.width - (listBox!.x + listBox!.width - 12)),
  ).toBeLessThanOrEqual(2);
  expect(Math.abs(headerBox!.x - iconBox!.x)).toBeLessThanOrEqual(4);
});

test("市场列表常驻，搜索切换详情，安装预览保持选中插件", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const first = list.getByRole("button", { name: /SDK 能力演示/ });
  const second = list.getByRole("button", { name: /市场工具/ });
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
  await expect(title).toHaveText("市场工具");
  await expect(page.getByRole("tab", { name: "描述", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(page.getByRole("tab", { name: "版本与来源", exact: true })).toHaveCount(0);
  const version = page.getByRole("button", { name: "选择版本", exact: true });
  await expect(version).toHaveText("1.0.0");
  const install = page.getByRole("button", { name: "安装", exact: true });
  const icon = await page.locator("article img").boundingBox();
  const heading = await title.boundingBox();
  const action = await install.boundingBox();
  const article = await page.locator("article").boundingBox();
  const versionBox = await version.boundingBox();
  expect(Math.round(icon!.width)).toBe(28);
  expect(Math.round(icon!.height)).toBe(28);
  const center = icon!.y + icon!.height / 2;
  for (const item of [heading!, versionBox!, action!]) {
    expect(item.y + item.height / 2).toBeCloseTo(center, 0);
  }
  expect(action!.x).toBeGreaterThan(versionBox!.x + versionBox!.width);
  expect(article!.x + article!.width - action!.x - action!.width).toBeCloseTo(20, 0);

  await version.click();
  const versions = page.getByRole("listbox", { name: "选择版本", exact: true });
  const versionSearch = page.getByRole("textbox", { name: "搜索版本", exact: true });
  await expect(versionSearch).toBeFocused();
  await versionSearch.press("ArrowDown");
  await expect(versions.getByRole("option", { name: /^0\.9\.0/ })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await versionSearch.press("Enter");
  await expect(version).toHaveText("0.9.0");
  await expect(version).toBeFocused();
  expect(await calls(page, "plugins_market_prepare")).toHaveLength(0);
  await install.click();
  expect((await calls(page, "plugins_market_prepare"))[0]!.args.offerId).toBe(
    "com.sol.market-two-0.9.0",
  );
  await page.getByRole("button", { name: "取消", exact: true }).click();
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
  await version.click();
  await expect(versions.getByRole("option")).toHaveCount(1);
  await versions.getByRole("option", { name: /^1\.0\.0/ }).click();
  expect(await calls(page, "plugins_market_prepare")).toHaveLength(1);
  await install.click();
  await expect(page.getByText("SHA-256 " + "a".repeat(64), { exact: true })).toBeVisible();
  expect((await calls(page, "plugins_market_prepare")).at(-1)!.args.offerId).toBe(
    "com.sol.sdk-demo",
  );
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await expect(title).toHaveText("SDK 能力演示");
  await expect(first).toHaveAttribute("aria-current", "true");
});

test("详情可查看已安装版本与可用版本的更新日志", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  await page.getByRole("tab", { name: "更新日志", exact: true }).click();
  await expect(page.getByText("已安装版本说明", { exact: true })).toBeVisible();
  await expect(page.getByText("0.2.0 更新说明", { exact: true })).toBeVisible();

  await list.getByRole("button", { name: /SDK 能力演示/ }).click();
  await page.getByRole("tab", { name: "更新日志", exact: true }).click();
  await expect(page.getByText("SDK 能力演示 的更新说明", { exact: true })).toBeVisible();
});

test("切换插件保留当前详情标签", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const changelog = page.getByRole("tab", { name: "更新日志", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  await changelog.click();
  await expect(page.getByText("已安装版本说明", { exact: true })).toBeVisible();
  await list.getByRole("button", { name: "第二工具", exact: true }).click();
  await expect(changelog).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("第二工具更新说明", { exact: true })).toBeVisible();
});

test("插件详情只滚动标签内容，标题与标签栏保持固定", async ({ page }) => {
  await page.setViewportSize({ width: 1080, height: 640 });
  await page.evaluate(() => {
    document.documentElement.style.width = "1080px";
    document.documentElement.style.height = "640px";
  });
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  const panel = page.locator("[data-plugin-settings]");
  await expect(panel).toBeVisible();
  const viewport = panel.locator('xpath=ancestor::*[@data-slot="scroll-area-viewport"][1]');
  const heading = page.getByRole("heading", { level: 2, name: "本地工具", exact: true });
  const tab = page.getByRole("tab", { name: "设置", exact: true });
  const [headingBox, tabBox] = await Promise.all([heading.boundingBox(), tab.boundingBox()]);
  const metrics = await viewport.evaluate((element) => ({
    scrollHeight: element.scrollHeight,
    clientHeight: element.clientHeight,
  }));
  expect(metrics.scrollHeight).toBeGreaterThan(metrics.clientHeight);
  await viewport.evaluate((element) => {
    element.scrollTop = 120;
  });
  await expect.poll(() => viewport.evaluate((element) => element.scrollTop)).toBe(120);
  const [scrolledHeading, scrolledTab] = await Promise.all([
    heading.boundingBox(),
    tab.boundingBox(),
  ]);
  expect(Math.abs(scrolledHeading!.y - headingBox!.y)).toBeLessThanOrEqual(1);
  expect(Math.abs(scrolledTab!.y - tabBox!.y)).toBeLessThanOrEqual(1);
});

test("已安装插件存在更高版本时显示更新标识", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const installed = list.getByRole("button", { name: "本地工具", exact: true });
  await expect(installed.getByText("有更新", { exact: true })).toBeVisible();
});

test("窄窗口上下排列，键盘选择插件且详情不横向溢出", async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 760 });
  await page.evaluate(() => {
    document.documentElement.style.width = "700px";
  });
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const second = list.getByRole("button", { name: /市场工具/ });
  await second.focus();
  await page.keyboard.press("Enter");
  await expect(second).toHaveAttribute("aria-current", "true");
  const title = page.locator("article h2");
  await expect(title).toHaveText("市场工具");
  const detail = await title.boundingBox();
  const bounds = await list.boundingBox();
  expect(detail!.y).toBeGreaterThanOrEqual(bounds!.y + bounds!.height);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(700);
  await page
    .locator(".settings-panel")
    .screenshot({ path: test.info().outputPath("market-reference-narrow.png") });
  const truncated = await title.evaluate((node) => {
    node.textContent = "很长的插件名称".repeat(12);
    return node.scrollWidth > node.clientWidth && node.scrollHeight === node.clientHeight;
  });
  expect(truncated).toBe(true);
  const install = page.getByRole("button", { name: "安装", exact: true });
  const version = page.getByRole("button", { name: "选择版本", exact: true });
  const [longName, choice, action, card] = await Promise.all([
    title.boundingBox(),
    version.boundingBox(),
    install.boundingBox(),
    page.locator("article").boundingBox(),
  ]);
  expect(action!.y + action!.height / 2).toBeCloseTo(longName!.y + longName!.height / 2, 0);
  expect(choice!.x + choice!.width).toBeLessThan(action!.x);
  expect(card!.x + card!.width - action!.x - action!.width).toBeCloseTo(20, 0);
});

test("详情横线标签切换内容，设置自动保存且支持键盘导航", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  const card = page.locator('[id="plugin-card-com.sol.installed"]');
  const [icon, name, version, disable, uninstall, article] = await Promise.all([
    card.getByRole("img", { name: "本地工具", exact: true }).boundingBox(),
    card.getByRole("heading", { name: "本地工具", exact: true }).boundingBox(),
    card.getByRole("button", { name: "更新到 0.2.0", exact: true }).boundingBox(),
    card.getByRole("button", { name: "禁用", exact: true }).boundingBox(),
    card.getByRole("button", { name: "卸载", exact: true }).boundingBox(),
    card.boundingBox(),
  ]);
  expect(icon!.x + icon!.width).toBeLessThan(name!.x);
  expect(Math.round(icon!.width)).toBe(28);
  expect(Math.round(icon!.height)).toBe(28);
  const center = icon!.y + icon!.height / 2;
  for (const item of [name!, version!, disable!, uninstall!]) {
    expect(item.y + item.height / 2).toBeCloseTo(center, 0);
  }
  expect(disable!.x).toBeGreaterThan(version!.x + version!.width);
  expect(uninstall!.x).toBeGreaterThan(disable!.x + disable!.width);
  expect(article!.x + article!.width - uninstall!.x - uninstall!.width).toBeCloseTo(20, 0);
  const description = page.getByRole("tab", { name: "描述", exact: true });
  await expect(
    page.getByRole("tablist", { name: "插件详情", exact: true }).getByRole("tab"),
  ).toHaveText(["描述", "更新日志", "指令", "设置", "权限"]);
  await expect(description).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("已经安装的工具插件", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "指令", exact: true }).click();
  await expect(page.getByRole("button", { name: "设置指令快捷键", exact: true })).toHaveCount(0);
  await expect(page.getByRole("switch", { name: "启用 运行工具", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "设为首选文本搜索", exact: true })).toHaveCount(0);
  await expect(
    page.locator('[data-command-id="com.sol.installed:run"]').getByText("tool", { exact: true }),
  ).toHaveCount(1);
  await expect(page.locator('[data-command-id="com.sol.installed:run"] img')).toHaveCount(1);
  await expect(page.locator('[data-command-id="com.sol.installed:inspect"] img')).toHaveCount(1);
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
  const phrases = page.getByRole("textbox", { name: "常用短语", exact: true });
  await expect(phrases).toHaveCount(1);
  await page.getByRole("button", { name: "添加项目", exact: true }).click();
  await phrases.last().fill("请稍候");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({
      prefix: "保存后的前缀",
      templates: [
        { id: expect.any(String), value: "已完成" },
        { id: expect.any(String), value: "请稍候" },
      ],
    });
  await expect(prefix).toBeVisible();
  await expect(prefix).toHaveValue("保存后的前缀");
  await prefix.fill("再次保存");
  await page.getByRole("button", { name: "删除项目", exact: true }).last().click();
  await expect(phrases).toHaveCount(1);
  const timeout = page.getByRole("spinbutton", { name: "请求超时（秒）", exact: true });
  await expect(timeout).toHaveAttribute("min", "1");
  await expect(timeout).toHaveAttribute("max", "60");
  await timeout.fill("30");
  await expect
    .poll(async () => (await calls(page, "plugins_settings_save")).at(-1)?.args.values)
    .toMatchObject({
      prefix: "再次保存",
      templates: [{ id: expect.any(String), value: "已完成" }],
      connection: { timeout: 30 },
    });
  await expect(page.locator("[data-plugin-settings]").getByRole("status")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "插件行为", exact: true })).toBeVisible();
  await expect(page.locator("[data-plugin-settings] details")).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "保活时长", exact: true })).toBeVisible();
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
  const add = page.getByRole("button", { name: "插件配置", exact: true });
  await add.click();
  await expect(page.getByRole("menuitem")).toHaveCount(7);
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

test("已安装插件显示目标版本并展开版本面板", async ({ page }) => {
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "本地工具", exact: true }).click();
  const update = page.getByRole("button", { name: "更新到 0.2.0", exact: true });
  await expect(update).toBeVisible();
  await update.click();
  const search = page.getByRole("textbox", { name: "搜索版本", exact: true });
  await expect(search).toBeFocused();
  const picker = page.getByRole("listbox", { name: "选择版本", exact: true });
  await expect(picker.getByRole("option", { name: /0\.2\.0/ })).toContainText("最新");
  await expect(picker.getByRole("option", { name: /0\.1\.0/ })).toContainText("当前");
  await search.fill("0.2");
  await expect(picker.getByRole("option")).toHaveCount(1);
  await search.fill("");
  await picker.getByRole("option", { name: /0\.1\.0/ }).click();
  await expect.poll(async () => (await calls(page, "plugins_market_prepare")).length).toBe(1);
  await expect(page.getByRole("heading", { name: "安装插件", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await update.click();
  await expect(picker).toBeVisible();
  await page.evaluate(() =>
    (
      window as unknown as { __SOL_E2E__: { emit: (event: string, payload: null) => void } }
    ).__SOL_E2E__.emit("window:hidden", null),
  );
  await expect(picker).toHaveCount(0);
});

test("设置菜单提供刷新、批量启停与更新入口", async ({ page }) => {
  const settings = page.getByRole("button", { name: "插件配置", exact: true });
  await settings.click();
  for (const name of ["插件源", "刷新市场", "禁用全部", "启用全部", "更新全部"]) {
    await expect(page.getByRole("menuitem", { name, exact: true })).toBeVisible();
  }
  await page.getByRole("menuitem", { name: "禁用全部", exact: true }).click();
  await expect
    .poll(async () => (await calls(page, "plugins_enable")).at(-1)?.args.enabled)
    .toBe(false);
  await settings.click();
  await page.getByRole("menuitem", { name: "启用全部", exact: true }).click();
  await expect
    .poll(async () => (await calls(page, "plugins_enable")).at(-1)?.args.enabled)
    .toBe(true);
});

test("新增来源在填写地址前保持草稿，不触发校验错误", async ({ page }) => {
  await page.getByRole("button", { name: "插件配置", exact: true }).click();
  await page.getByRole("menuitem", { name: "插件源", exact: true }).click();
  await page.getByRole("button", { name: "添加来源", exact: true }).click();
  await page.getByRole("combobox", { name: "来源类型", exact: true }).click();
  await page.getByRole("option", { name: "Git 仓库", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect
    .poll(
      async () =>
        await page.evaluate(() => window.__SOL_E2E__.state.settings.value.pluginSources.length),
    )
    .toBe(1);
  const address = page.getByRole("textbox", { name: "来源地址", exact: true });
  await address.fill("https://example.com/repo.git");
  await address.press("Tab");
  await expect
    .poll(
      async () =>
        await page.evaluate(() => window.__SOL_E2E__.state.settings.value.pluginSources.length),
    )
    .toBe(2);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("来源卡片显示状态，展开编辑、停用和移除即时保存", async ({ page }) => {
  await expect(page.getByRole("button", { name: "管理插件源", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "插件配置", exact: true }).click();
  await page.getByRole("menuitem", { name: "插件源", exact: true }).click();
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
