// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, shallowRef, type App } from "vue";
import { DEFAULT_PLUGIN_PREFERENCES, DEFAULT_SETTINGS } from "@sol/core";
import TooltipProvider from "../../../../../packages/ui/src/components/ui/tooltip/TooltipProvider.vue";
import PluginHostPreferences from "../../components/PluginHostPreferences.vue";

const mocks = vi.hoisted(() => ({ store: null as any }));
vi.mock("@/composables/use-settings", () => ({ useSettings: () => mocks.store }));
const pluginId = "org.sol.preferences";
const commandId = "org.sol.preferences:inspect";
let app: App | undefined;
let root: HTMLDivElement;
const flush = async () => {
  await nextTick();
  await vi.advanceTimersByTimeAsync(0);
  await nextTick();
};
function control(name: string): HTMLButtonElement {
  return root.querySelector('button[role="switch"][aria-label="' + name + '"]')!;
}
async function mount(available = true, minimizable = true): Promise<void> {
  app = createApp(() =>
    h(TooltipProvider, null, () =>
      h(PluginHostPreferences, {
        pluginId,
        availability: { autoDetach: available, launchAtStartup: available },
        commands: [
          {
            id: commandId,
            pluginId,
            name: "查看输入",
            type: "ui",
            variantId: null,
            minimizable,
          } as any,
        ],
      }),
    ),
  );
  app.mount(root);
  await flush();
}

beforeEach(() => {
  vi.useFakeTimers();
  root = document.createElement("div");
  document.body.append(root);
  mocks.store = {
    snapshot: shallowRef({ revision: 0, value: structuredClone(DEFAULT_SETTINGS) }),
    error: shallowRef(null),
    ensureLoaded: vi.fn(async () => {}),
    load: vi.fn(async () => {}),
    save: vi.fn(async (value, revision) => {
      const next = { revision: revision + 1, value };
      mocks.store.snapshot.value = next;
      return next;
    }),
  };
});
afterEach(async () => {
  app?.unmount();
  app = undefined;
  await flush();
  root.remove();
  vi.useRealTimers();
});

describe("插件宿主偏好自动保存", () => {
  it("首次读取失败时禁用控件，重新读取成功后允许编辑", async () => {
    mocks.store.snapshot.value = null;
    mocks.store.error.value = { code: "settings_io", message: "暂时无法读取" };
    mocks.store.load.mockImplementationOnce(async () => {
      mocks.store.snapshot.value = { revision: 0, value: structuredClone(DEFAULT_SETTINGS) };
      mocks.store.error.value = null;
    });
    await mount();
    expect(control("自动分离窗口").disabled).toBe(true);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("暂时无法读取");
    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click();
    await flush();
    expect(control("自动分离窗口").disabled).toBe(false);
    expect(root.querySelector('[role="alert"]')).toBeNull();
    expect(mocks.store.save).not.toHaveBeenCalled();
  });

  it("120ms 合并连续修改，保存完整值且没有常驻保存按钮", async () => {
    await mount();
    control("自动分离窗口").click();
    await flush();
    await vi.advanceTimersByTimeAsync(80);
    control("跟随启动").click();
    await flush();
    await vi.advanceTimersByTimeAsync(119);
    expect(mocks.store.save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    await flush();
    expect(mocks.store.save).toHaveBeenCalledTimes(1);
    expect(mocks.store.save.mock.calls[0]).toEqual([
      {
        ...DEFAULT_SETTINGS,
        pluginPreferences: {
          [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, autoDetach: true, launchAtStartup: true },
        },
      },
      0,
    ]);
    expect(
      [...root.querySelectorAll("button")].some((button) => button.textContent?.includes("保存")),
    ).toBe(false);
    expect(root.querySelector('[role="status"]')).toBeNull();
  });

  it("其他设置更新时合并最新快照，不用旧的完整文档覆盖它", async () => {
    await mount();
    control("自动分离窗口").click();
    await flush();
    mocks.store.snapshot.value = {
      revision: 4,
      value: { ...structuredClone(DEFAULT_SETTINGS), placeholder: "其他窗口的新值" },
    };
    await flush();
    await vi.advanceTimersByTimeAsync(120);
    expect(mocks.store.save).toHaveBeenCalledWith(
      expect.objectContaining({ placeholder: "其他窗口的新值" }),
      4,
    );
  });

  it("偏好发生外部冲突时保留草稿并停止保存，重新读取后采用确认值", async () => {
    await mount();
    control("自动分离窗口").click();
    await flush();
    mocks.store.snapshot.value = {
      revision: 1,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        pluginPreferences: { [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, launchAtStartup: true } },
      },
    };
    await flush();
    await vi.advanceTimersByTimeAsync(120);
    expect(mocks.store.save).not.toHaveBeenCalled();
    expect(control("自动分离窗口").getAttribute("aria-checked")).toBe("true");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("重新读取");
    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click();
    await flush();
    expect(mocks.store.load).toHaveBeenCalledOnce();
    expect(control("自动分离窗口").getAttribute("aria-checked")).toBe("false");
    expect(control("跟随启动").getAttribute("aria-checked")).toBe("true");
  });

  it("写入失败保留未确认开关并允许显式重试", async () => {
    mocks.store.save.mockRejectedValueOnce({ code: "settings_io", message: "文件占用" });
    await mount();
    control("自动分离窗口").click();
    await flush();
    await vi.advanceTimersByTimeAsync(120);
    expect(control("自动分离窗口").getAttribute("aria-checked")).toBe("true");
    expect(mocks.store.snapshot.value.revision).toBe(0);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("文件占用");
    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click();
    await flush();
    expect(mocks.store.save).toHaveBeenCalledTimes(2);
    expect(mocks.store.snapshot.value.value.pluginPreferences[pluginId].autoDetach).toBe(true);
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it("迟到保存结果不覆盖等待期间发布的新偏好", async () => {
    let resolveSave!: (value: unknown) => void;
    mocks.store.save.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSave = resolve;
        }),
    );
    await mount();
    control("自动分离窗口").click();
    await flush();
    await vi.advanceTimersByTimeAsync(120);
    const submitted = mocks.store.save.mock.calls[0][0];
    mocks.store.snapshot.value = {
      revision: 2,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        pluginPreferences: { [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, launchAtStartup: true } },
      },
    };
    await flush();
    resolveSave({ revision: 1, value: submitted });
    await flush();
    expect(mocks.store.snapshot.value.revision).toBe(2);
    expect(control("自动分离窗口").getAttribute("aria-checked")).toBe("true");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("重新读取");
    expect(mocks.store.save).toHaveBeenCalledOnce();
  });

  it("关闭表单会提交尚未到时的修改，避免丢失最后一次点击", async () => {
    await mount();
    control("自动分离窗口").click();
    await flush();
    app!.unmount();
    app = undefined;
    await flush();
    expect(mocks.store.save).toHaveBeenCalledOnce();
    expect(mocks.store.snapshot.value.value.pluginPreferences[pluginId].autoDetach).toBe(true);
  });

  it("不可用开关禁用并说明原因，已有非预设分钟值仍可显示", async () => {
    mocks.store.snapshot.value = {
      revision: 1,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        pluginPreferences: { [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, sessionIdleMinutes: 2 } },
      },
    };
    await mount(false);
    expect(control("自动分离窗口").disabled).toBe(true);
    expect(control("跟随启动").disabled).toBe(true);
    expect(root.querySelectorAll('[role="switch"]').length).toBe(2);
    expect(root.querySelector('[aria-label="没有可分离的嵌入 UI 指令。"]')).not.toBeNull();
    expect(
      root.querySelector('[aria-label="需要启用的嵌入单实例指令，或最近使用的启用 UI 指令。"]'),
    ).not.toBeNull();
    expect(root.querySelector('[role="combobox"][aria-label="保活时长"]')?.textContent).toContain(
      "2 分钟",
    );
    expect(mocks.store.save).not.toHaveBeenCalled();
  });

  it("最小化位置按指令读取并显示宿主覆盖值", async () => {
    mocks.store.snapshot.value = {
      revision: 1,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        commandPreferences: {
          [commandId]: { enabled: true, minimizeTo: "tray" },
        },
      },
    };
    await mount();
    expect(
      root.querySelector('[role="combobox"][aria-label="查看输入最小化到"]')?.textContent,
    ).toContain("系统托盘");
    expect(
      root
        .querySelector('[role="combobox"][aria-label="查看输入最小化到"]')
        ?.getAttribute("data-size"),
    ).toBe("default");
    expect(
      root.querySelector('[role="combobox"][aria-label="保活时长"]')?.getAttribute("data-size"),
    ).toBe("default");
    expect(mocks.store.save).not.toHaveBeenCalled();
  });

  it("最小化位置支持读取并显示不显示选项", async () => {
    mocks.store.snapshot.value = {
      revision: 1,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        commandPreferences: {
          [commandId]: { enabled: true, minimizeTo: "none" },
        },
      },
    };
    await mount();
    expect(
      root.querySelector('[role="combobox"][aria-label="查看输入最小化到"]')?.textContent,
    ).toContain("不显示");
    expect(mocks.store.save).not.toHaveBeenCalled();
  });

  it("不可最小化的指令不显示最小化位置配置", async () => {
    await mount(true, false);
    expect(root.querySelector('[role="combobox"][aria-label="查看输入最小化到"]')).toBeNull();
  });
});
