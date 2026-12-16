// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, shallowRef, type App } from "vue";
import type { JsonObject, PluginSummary, SettingsSnapshot } from "@sol/core";
import TooltipProvider from "../../../../../packages/ui/src/components/ui/tooltip/TooltipProvider.vue";
import PluginSettingsPanel from "../../components/PluginSettingsPanel.vue";
import { setLanguage } from "../../composables/use-i18n.js";

const mocks = vi.hoisted(() => ({ save: vi.fn(), list: vi.fn() }));
vi.mock("@/lib/host", () => ({
  host: { pluginSettingsSave: mocks.save, pluginsList: mocks.list },
  asHostError: (cause: unknown) => cause as { code: string; message: string },
}));
const plugin = shallowRef<PluginSummary>();
let app: App | undefined;
let root: HTMLDivElement;
let snapshot: SettingsSnapshot<JsonObject>;
const flush = async () => {
  await nextTick();
  await vi.advanceTimersByTimeAsync(0);
  await nextTick();
};
async function edit(value: string): Promise<void> {
  const input = root.querySelector("input")!;
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  await flush();
}

beforeEach(async () => {
  vi.useFakeTimers();
  mocks.save.mockReset();
  mocks.list.mockReset();
  snapshot = { revision: 0, values: { prefix: "" } };
  plugin.value = {
    id: "org.sol.settings",
    name: "配置测试",
    description: "",
    version: "1.0.0",
    iconUrl: "",
    enabled: true,
    permissions: [],
    behaviorAvailability: { autoDetach: false, launchAtStartup: false },
    commands: [],
    settingsForm: { fields: [{ key: "prefix", type: "input", label: "前缀" }] },
    settings: snapshot,
    settingsEntry: "settings.html",
  };
  mocks.save.mockImplementation(async (_id: string, values: JsonObject, revision: number) => {
    snapshot = { revision: revision + 1, values };
    return snapshot;
  });
  mocks.list.mockImplementation(async () => [{ ...plugin.value, settings: snapshot }]);
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(() =>
    h(TooltipProvider, null, () =>
      h(PluginSettingsPanel, { plugin: plugin.value!, disabled: false }),
    ),
  );
  app.mount(root);
  await flush();
});
afterEach(async () => {
  app?.unmount();
  app = undefined;
  await flush();
  root.remove();
  setLanguage("zh-CN");
  vi.useRealTimers();
});

describe("插件配置自动保存", () => {
  it("合并连续输入，仅在停顿后提交，不显示保存或独立设置页按钮", async () => {
    await edit("a");
    await vi.advanceTimersByTimeAsync(200);
    await edit("ab");
    await vi.advanceTimersByTimeAsync(299);
    expect(mocks.save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith("org.sol.settings", { prefix: "ab" }, 0);
    expect(root.querySelector("input")!.value).toBe("ab");
    expect(root.querySelector("button")).toBeNull();
    expect(root.querySelector('[role="status"]')).toBeNull();
  });

  it("密钥只更新 revision 时保留待提交的普通配置并使用最新 revision", async () => {
    await edit("普通配置");
    plugin.value = { ...plugin.value!, settings: { revision: 1, values: { prefix: "" } } };
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith(
      "org.sol.settings",
      { prefix: "普通配置" },
      1,
    );
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it("密钥更新与普通配置提交竞争时重新读取 revision 后自动重试", async () => {
    mocks.save.mockImplementationOnce(async () => {
      snapshot = { revision: 1, values: { prefix: "" } };
      throw { code: "CONFLICT", message: "配置已变更" };
    });
    await edit("保留配置");
    await vi.advanceTimersByTimeAsync(600);
    expect(mocks.save).toHaveBeenLastCalledWith("org.sol.settings", { prefix: "保留配置" }, 1);
    expect(mocks.save).toHaveBeenCalledTimes(2);
    expect(root.querySelector("input")!.value).toBe("保留配置");
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it("迟到的保存结果不会覆盖另一个页面的更新，保留当前输入并停止排队提交", async () => {
    let finish!: (value: SettingsSnapshot<JsonObject>) => void;
    mocks.save.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    await edit("第一份");
    await vi.advanceTimersByTimeAsync(300);
    await edit("正在编辑");
    plugin.value = { ...plugin.value!, settings: { revision: 2, values: { prefix: "外部修改" } } };
    await flush();
    finish({ revision: 1, values: { prefix: "第一份" } });
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledOnce();
    expect(root.querySelector("input")!.value).toBe("正在编辑");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("重新读取");
  });

  it("跟随宿主语言切换本地化文案", async () => {
    plugin.value = {
      ...plugin.value!,
      settingsForm: {
        fields: [
          {
            key: "target",
            type: "select",
            label: { "zh-CN": "目标语言", "en-US": "Target language" },
            description: { "zh-CN": "选择目标语言", "en-US": "Choose a target language" },
            options: [
              {
                label: { "zh-CN": "简体中文", "en-US": "Simplified Chinese" },
                value: "zh-CN",
              },
            ],
          },
          {
            key: "providers",
            type: "list",
            label: { "zh-CN": "供应商", "en-US": "Providers" },
            addLabel: { "zh-CN": "添加供应商", "en-US": "Add provider" },
            item: {
              title: { "zh-CN": "供应商", "en-US": "Provider" },
              fields: [
                {
                  key: "name",
                  type: "input",
                  label: { "zh-CN": "名称", "en-US": "Name" },
                },
              ],
            },
          },
        ],
      },
      settings: { revision: 0, values: { target: "zh-CN", providers: [] } },
    };
    await flush();
    expect(root.textContent).toContain("目标语言");
    expect(root.textContent).toContain("选择目标语言");
    expect(root.textContent).toContain("添加供应商");

    setLanguage("en-US");
    await flush();
    expect(root.textContent).toContain("Target language");
    expect(root.textContent).toContain("Choose a target language");
    expect(root.textContent).toContain("Add provider");
    expect(root.textContent).not.toContain("目标语言");
    expect(root.textContent).not.toContain("添加供应商");
  });

  it("优先使用插件 languages 表，缺失时回退宿主文案", async () => {
    plugin.value = {
      ...plugin.value!,
      settingsForm: {
        languages: {
          "zh-CN": {
            "target.label": "目标语言",
            "target.description": "选择目标语言",
            "providers.add": "添加供应商",
            "provider.title": "供应商",
            "name.label": "名称",
            "plugins.settings": "插件表配置",
          },
          "en-US": {
            "target.label": "Target language",
            "target.description": "Choose a target language",
            "providers.add": "Add provider",
            "provider.title": "Provider",
            "name.label": "Name",
            "plugins.settings": "Plugin table settings",
          },
        },
        fields: [
          {
            key: "target",
            type: "input",
            label: "t:target.label",
            description: "t:target.description",
          },
          { key: "host", type: "input", label: "t:settings.cancel" },
          {
            key: "providers",
            type: "list",
            label: "t:plugins.settings",
            addLabel: "t:providers.add",
            item: {
              title: "t:provider.title",
              fields: [{ key: "name", type: "input", label: "t:name.label" }],
            },
          },
        ],
      },
      settings: { revision: 1, values: { target: "", host: "", providers: [{ id: "a" }] } },
    };
    await flush();
    expect(root.textContent).toContain("目标语言");
    expect(root.textContent).toContain("选择目标语言");
    expect(root.textContent).toContain("插件表配置");
    expect(root.textContent).toContain("取消");
    expect(root.textContent).toContain("供应商");
    expect(root.textContent).toContain("名称");

    setLanguage("en-US");
    await flush();
    expect(root.textContent).toContain("Target language");
    expect(root.textContent).toContain("Choose a target language");
    expect(root.textContent).toContain("Plugin table settings");
    expect(root.textContent).toContain("Add provider");
    expect(root.textContent).toContain("Cancel");
    expect(root.textContent).toContain("Provider");
    expect(root.textContent).toContain("Name");
    expect(root.textContent).not.toContain("目标语言");
  });

  it("配置字段全部隐藏时显示空配置提示", async () => {
    plugin.value = {
      ...plugin.value!,
      settingsForm: {
        fields: [{ key: "engine", type: "input", hidden: true }],
      },
      settings: { revision: 0, values: {} },
    };
    await flush();
    expect(root.querySelector("fieldset")).toBeNull();
    expect(root.textContent).toContain("暂无可配置项");
  });

  it("按 fields 顺序渲染设置字段", async () => {
    plugin.value = {
      ...plugin.value!,
      settingsForm: {
        fields: [
          {
            key: "deepl",
            type: "object",
            label: "DeepL",
            fields: [{ key: "apiKey", type: "input", label: "API Key" }],
          },
          { key: "engine", type: "input", label: "默认引擎" },
          {
            key: "microsoft",
            type: "object",
            label: "Microsoft Translator",
            fields: [{ key: "apiKey", type: "input", label: "订阅密钥" }],
          },
          { key: "target", type: "input", label: "目标语言" },
        ],
      },
      settings: { revision: 0, values: {} },
    };
    await flush();
    const labels = [...root.querySelectorAll("span,label")].map((element) =>
      element.textContent?.trim(),
    );
    expect(labels.indexOf("DeepL")).toBeGreaterThanOrEqual(0);
    expect(labels.indexOf("DeepL")).toBeLessThan(labels.indexOf("默认引擎"));
    expect(labels.indexOf("默认引擎")).toBeLessThan(labels.indexOf("Microsoft Translator"));
    expect(labels.indexOf("Microsoft Translator")).toBeLessThan(labels.indexOf("目标语言"));
  });

  it("离开详情时提交最后一次尚未到时的编辑", async () => {
    await edit("最后一次输入");
    app!.unmount();
    app = undefined;
    await flush();
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith(
      "org.sol.settings",
      { prefix: "最后一次输入" },
      0,
    );
  });

  it("保存期间的新修改在失败后自动用最新值重试", async () => {
    let fail!: (error: unknown) => void;
    mocks.save.mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          fail = reject;
        }),
    );
    await edit("https://");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledTimes(1);

    await edit("https://example.com/v1");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledTimes(1);

    fail({ code: "INVALID_ARGUMENT", message: "HTTP 地址无效" });
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledTimes(2);
    expect(mocks.save).toHaveBeenLastCalledWith(
      "org.sol.settings",
      { prefix: "https://example.com/v1" },
      0,
    );
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it("保存失败且期间没有新修改时保留错误等待手动重试", async () => {
    mocks.save.mockRejectedValueOnce({ code: "INVALID_ARGUMENT", message: "HTTP 地址无效" });
    await edit("https://");
    await vi.advanceTimersByTimeAsync(300);
    await flush();
    await vi.advanceTimersByTimeAsync(900);
    expect(mocks.save).toHaveBeenCalledTimes(1);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("HTTP 地址无效");
  });

  it("列表项新增及必填输入框为空时不立即保存，全部填完后保存，清空后失焦再校验", async () => {
    snapshot = { revision: 0, values: { sites: [] } };
    plugin.value = {
      ...plugin.value!,
      settingsForm: {
        fields: [
          {
            key: "sites",
            type: "list",
            label: "网站列表",
            addLabel: "添加网站",
            item: {
              fields: [
                { key: "name", type: "input", label: "名称", required: true },
                { key: "url", type: "input", label: "网址", required: true },
              ],
            },
          },
        ],
      },
      settings: snapshot,
    };
    await flush();

    // 点击添加网站，新增空项时不立即触发保存。
    const addBtn = [...root.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("添加网站"),
    )!;
    addBtn.click();
    await flush();
    await vi.advanceTimersByTimeAsync(600);
    expect(mocks.save).not.toHaveBeenCalled();

    // 只填名称、网址仍为空时也不立即保存，且从名称切焦到网址时不触发保存。
    const inputs = () => [...root.querySelectorAll("input")];
    inputs()[0]!.value = "GitHub";
    inputs()[0]!.dispatchEvent(new Event("input", { bubbles: true }));
    await flush();
    inputs()[0]!.dispatchEvent(
      new FocusEvent("focusout", { bubbles: true, relatedTarget: inputs()[1]! }),
    );
    await vi.advanceTimersByTimeAsync(600);
    expect(mocks.save).not.toHaveBeenCalled();

    // 网址也填完后，防抖保存成功。
    inputs()[1]!.value = "https://github.com";
    inputs()[1]!.dispatchEvent(new Event("input", { bubbles: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledTimes(1);

    // 清空名称时输入阶段不立即报错，失焦到行外后才触发保存校验。
    inputs()[0]!.value = "";
    inputs()[0]!.dispatchEvent(new Event("input", { bubbles: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(600);
    expect(mocks.save).toHaveBeenCalledTimes(1);

    inputs()[0]!.dispatchEvent(new FocusEvent("focusout", { bubbles: true, relatedTarget: null }));
    await flush();
    expect(mocks.save).toHaveBeenCalledTimes(2);
  });
});
