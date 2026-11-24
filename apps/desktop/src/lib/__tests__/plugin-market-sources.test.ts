// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, shallowRef, type App } from "vue";
import { DEFAULT_SETTINGS, type PluginMarketSource } from "@sol/core";
import PluginMarketSources from "../../components/PluginMarketSources.vue";

const mocks = vi.hoisted(() => ({ store: null as unknown }));
vi.mock("@/composables/use-settings", () => ({ useSettings: () => mocks.store }));
const source: PluginMarketSource = {
  id: "local",
  name: "本地",
  kind: "directory",
  url: "C:/market",
  enabled: true,
};
function createStore() {
  const snapshot = shallowRef({
    revision: 0,
    value: { ...structuredClone(DEFAULT_SETTINGS), pluginSources: [structuredClone(source)] },
  });
  return {
    snapshot,
    error: shallowRef<{ message: string } | null>(null),
    ensureLoaded: vi.fn(async () => {}),
    load: vi.fn(async () => {}),
    save: vi.fn(async (value: typeof DEFAULT_SETTINGS, revision: number) => {
      const next = { revision: revision + 1, value };
      snapshot.value = next;
      return next;
    }),
  };
}
let store: ReturnType<typeof createStore>;
let app: App | undefined;
let root: HTMLDivElement;
const flush = async () => {
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
};
async function mount(props: Record<string, unknown> = {}): Promise<void> {
  app = createApp(PluginMarketSources, props);
  app.mount(root);
  await flush();
}
async function input(name: string, value: string, finish = true): Promise<void> {
  const field = root.querySelector<HTMLInputElement>(`input[aria-label="${name}"]`)!;
  field.value = value;
  field.dispatchEvent(new Event("input"));
  if (finish) field.dispatchEvent(new Event("change"));
  await flush();
}
beforeEach(() => {
  root = document.createElement("div");
  document.body.append(root);
  store = createStore();
  mocks.store = store;
});
afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
});

describe("市场来源即时保存", () => {
  it("编辑名称使用最新完整设置与 revision，保留其他窗口更改", async () => {
    await mount();
    await input("来源名称", "草稿", false);
    store.snapshot.value = {
      revision: 4,
      value: { ...store.snapshot.value.value, placeholder: "其他窗口" },
    };
    await flush();
    await input("来源名称", "新名称");
    expect(store.save).toHaveBeenCalledWith(
      expect.objectContaining({
        placeholder: "其他窗口",
        pluginSources: [{ ...source, name: "新名称" }],
      }),
      4,
    );
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });
  it("来源并发修改保留草稿并阻止覆盖，重新读取后采用新来源", async () => {
    await mount();
    await input("来源名称", "草稿", false);
    store.snapshot.value = {
      revision: 1,
      value: { ...store.snapshot.value.value, pluginSources: [{ ...source, name: "外部" }] },
    };
    await flush();
    expect(root.querySelector<HTMLInputElement>('input[aria-label="来源名称"]')!.value).toBe(
      "草稿",
    );
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("重新读取");
    expect(store.save).not.toHaveBeenCalled();
    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click();
    await flush();
    expect(root.querySelector<HTMLInputElement>('input[aria-label="来源名称"]')!.value).toBe(
      "外部",
    );
  });
  it("保存失败保留地址并可重试", async () => {
    store.save.mockRejectedValueOnce({ code: "settings_io", message: "磁盘暂不可写" });
    await mount();
    await input("来源地址", "C:/new-market");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("磁盘暂不可写");
    expect(root.querySelector<HTMLInputElement>('input[aria-label="来源地址"]')!.value).toBe(
      "C:/new-market",
    );
    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click();
    await flush();
    expect(store.snapshot.value.value.pluginSources[0]!.url).toBe("C:/new-market");
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });
  it("迟到保存响应不会把较新的来源覆盖为已保存草稿", async () => {
    store.save.mockImplementationOnce(async (value) => {
      store.snapshot.value = {
        revision: 3,
        value: { ...value, pluginSources: [{ ...source, name: "更新的外部名称" }] },
      };
      return { revision: 1, value };
    });
    await mount();
    await input("来源名称", "旧请求");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("重新读取");
    expect(root.querySelector<HTMLInputElement>('input[aria-label="来源名称"]')!.value).toBe(
      "旧请求",
    );
  });
  it("Git 来源保存仓库内路径", async () => {
    store.snapshot.value = {
      revision: 0,
      value: {
        ...structuredClone(DEFAULT_SETTINGS),
        pluginSources: [
          { ...structuredClone(source), kind: "git", url: "https://example.com/repo.git" },
        ],
      },
    };
    await mount();
    await input("仓库内路径（可选）", "plugins/market");
    expect(store.save).toHaveBeenCalledWith(
      expect.objectContaining({
        pluginSources: [expect.objectContaining({ path: "plugins/market" })],
      }),
      0,
    );
  });
  it("移除来源即时保存，不调用卸载", async () => {
    await mount();
    const button = root.querySelector<HTMLButtonElement>('button[aria-label="移除来源"]')!;
    button.click();
    await flush();
    expect(store.snapshot.value.value.pluginSources).toEqual([]);
    expect(store.save).toHaveBeenCalledTimes(1);
  });
  it("显示与当前 Sol SDK 不兼容的插件数量", async () => {
    await mount({
      statuses: [{ sourceId: "local", refreshedAt: 1, error: null, incompatible: 2 }],
    });
    expect(root.textContent).toContain("2 个插件与当前 Sol SDK 不兼容");
  });
  it("没有不兼容报价时不显示提示", async () => {
    await mount({
      statuses: [{ sourceId: "local", refreshedAt: 1, error: null, incompatible: 0 }],
    });
    expect(root.textContent).not.toContain("不兼容");
  });
});
