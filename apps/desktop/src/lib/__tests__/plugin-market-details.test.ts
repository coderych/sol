// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, shallowRef, type App } from "vue";
import { DEFAULT_SETTINGS, type PluginMarketSnapshot, type PluginMarketSource } from "@sol/core";
import PluginMarket from "../../components/PluginMarket.vue";

const mocks = vi.hoisted(() => ({
  store: null as unknown,
  market: null as unknown,
}));

vi.mock("@/composables/use-settings", () => ({ useSettings: () => mocks.store }));
vi.mock("@/lib/host", () => ({
  host: {
    pluginsMarket: vi.fn(async () => mocks.market),
    pluginsMarketPrepare: vi.fn(),
    pluginsDiscard: vi.fn(),
    notifyError: vi.fn(async () => {}),
  },
  asHostError: (cause: unknown) => ({ message: String(cause) }),
}));

const source: PluginMarketSource = {
  id: "official",
  name: "官方市场",
  kind: "directory",
  url: "C:/market",
  enabled: true,
};

const snapshot: PluginMarketSnapshot = {
  sources: [{ sourceId: "official", refreshedAt: 1, error: null, incompatible: 0 }],
  plugins: [
    {
      id: "com.sol.translate",
      name: "翻译",
      description: "翻译插件",
      version: "0.1.0",
      offers: [
        {
          offerId: "offer-1",
          sourceId: "official",
          version: "0.1.0",
          url: "translate/0.1.0.zip",
          sha256: "0".repeat(64),
          commands: [
            {
              id: "com.sol.translate:translate",
              name: "翻译",
              type: "ui",
              matches: [
                { type: "keyword", value: "fy", mode: "prefix" },
                { type: "text", minLength: 1 },
              ],
            },
          ],
          permissions: ["http", "process:exec", "clipboard:write"],
          httpScopes: [{ origin: null, originSetting: "baseUrl", paths: ["/*"] }],
        },
      ],
    },
  ],
};

let app: App | undefined;
let root: HTMLDivElement;

const flush = async () => {
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
};

beforeEach(() => {
  root = document.createElement("div");
  document.body.append(root);
  mocks.store = {
    snapshot: shallowRef({
      revision: 0,
      value: { ...structuredClone(DEFAULT_SETTINGS), pluginSources: [structuredClone(source)] },
    }),
    ensureLoaded: vi.fn(async () => {}),
  };
  mocks.market = snapshot;
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
});

describe("未安装插件详情展示", () => {
  it("显示指令与权限标签页内容，含高危权限与网络作用域", async () => {
    app = createApp(PluginMarket, { installed: [], installing: false });
    app.mount(root);
    await flush();

    const tabs = Array.from(root.querySelectorAll<HTMLElement>('[role="tab"]'));
    expect(tabs.map((tab) => tab.textContent?.trim())).toEqual([
      "描述",
      "更新日志",
      "指令",
      "权限",
    ]);

    const commandRow = root.querySelector('[data-command-id="com.sol.translate:translate"]');
    expect(commandRow?.textContent).toContain("翻译");
    expect(commandRow?.textContent).toContain("界面");
    expect(commandRow?.textContent).toContain("fy");
    expect(commandRow?.textContent).toContain("文本");

    expect(root.textContent).toContain("process:exec");
    expect(root.textContent).toContain("(高危)");
    expect(root.textContent).toContain("clipboard:write");
    expect(root.textContent).toContain("允许访问的网络地址与路径");
    expect(root.textContent).toContain("尚未配置服务地址");
    expect(root.textContent).toContain("/*");
  });

  it("未声明指令与权限时显示空状态提示", async () => {
    mocks.market = {
      sources: snapshot.sources,
      plugins: [
        {
          id: "com.sol.empty",
          name: "空插件",
          description: null,
          version: "0.1.0",
          offers: [
            {
              offerId: "offer-empty",
              sourceId: "official",
              version: "0.1.0",
              url: "empty/0.1.0.zip",
              sha256: "0".repeat(64),
            },
          ],
        },
      ],
    } satisfies PluginMarketSnapshot;

    app = createApp(PluginMarket, { installed: [], installing: false });
    app.mount(root);
    await flush();

    expect(root.textContent).toContain("暂无指令");
    expect(root.textContent).toContain("无需额外权限");
  });
});
