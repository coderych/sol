// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, shallowRef, type App } from "vue";
import type { JsonObject, PluginSummary, SettingsSnapshot } from "@sol/core";
import PluginSettingsPanel from "../../components/PluginSettingsPanel.vue";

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
    official: false,
    behaviorAvailability: { autoDetach: false, launchAtStartup: false },
    commands: [],
    settingsSchema: { type: "object", properties: { prefix: { type: "string", title: "前缀" } } },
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
  app = createApp(() => h(PluginSettingsPanel, { plugin: plugin.value!, disabled: false }));
  app.mount(root);
  await flush();
});
afterEach(async () => {
  app?.unmount();
  app = undefined;
  await flush();
  root.remove();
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
});
