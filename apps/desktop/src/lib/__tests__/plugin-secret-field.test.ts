// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import type { JsonObject, SettingsSnapshot } from "@sol/core";
import PluginSecretField from "../../components/PluginSecretField.vue";

const mocks = vi.hoisted(() => ({ has: vi.fn(), save: vi.fn(), remove: vi.fn() }));
vi.mock("@/lib/host", () => ({
  host: {
    pluginSecretHas: mocks.has,
    pluginSecretSave: mocks.save,
    pluginSecretRemove: mocks.remove,
  },
  asHostError: (cause: unknown) => cause as { message: string },
}));
let app: App | undefined;
let root: HTMLDivElement;
const snapshot: SettingsSnapshot<JsonObject> = { revision: 1, values: {} };
const flush = async () => {
  await nextTick();
  await vi.advanceTimersByTimeAsync(0);
  await nextTick();
};
async function mount(configured = false): Promise<void> {
  mocks.has.mockResolvedValue(configured);
  app = createApp(PluginSecretField, {
    pluginId: "org.sol.secret",
    field: "demoSecret",
    label: "演示密钥",
  });
  app.mount(root);
  await flush();
}
async function edit(value: string): Promise<void> {
  const input = root.querySelector("input")!;
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  await flush();
}
beforeEach(() => {
  vi.useFakeTimers();
  mocks.has.mockReset();
  mocks.save.mockReset().mockResolvedValue(snapshot);
  mocks.remove.mockReset().mockResolvedValue(snapshot);
  root = document.createElement("div");
  document.body.append(root);
});
afterEach(async () => {
  app?.unmount();
  app = undefined;
  await flush();
  root.remove();
  vi.useRealTimers();
});

describe("插件密钥自动保存", () => {
  it("已有密钥只显示密码占位，没有按钮、描述或状态提示，首次读取不提交", async () => {
    await mount(true);
    const input = root.querySelector("input")!;
    expect(input.type).toBe("password");
    expect(input.value).toBe("");
    expect(input.placeholder).toBe("••••••••");
    expect(root.querySelector("button, p, [role=status]")).toBeNull();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).not.toHaveBeenCalled();
    expect(mocks.remove).not.toHaveBeenCalled();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.remove).toHaveBeenCalledExactlyOnceWith("org.sol.secret", "demoSecret");
    expect(input.placeholder).toBe("输入演示密钥");
  });

  it("停顿后合并连续输入，保留密钥中的空格并继续以密码形式展示", async () => {
    await mount();
    await edit("first");
    await vi.advanceTimersByTimeAsync(200);
    await edit(" final key ");
    await vi.advanceTimersByTimeAsync(299);
    expect(mocks.save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith(
      "org.sol.secret",
      "demoSecret",
      " final key ",
    );
    expect(root.querySelector("input")!.value).toBe(" final key ");
  });

  it("保存期间可以继续输入，旧结果不覆盖新输入且后续更改继续提交", async () => {
    let finish!: (value: SettingsSnapshot<JsonObject>) => void;
    mocks.save.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    await mount();
    await edit("first-key");
    await vi.advanceTimersByTimeAsync(300);
    expect(root.querySelector("input")!.disabled).toBe(false);
    await edit("new-key");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenCalledOnce();
    finish(snapshot);
    await flush();
    expect(root.querySelector("input")!.value).toBe("new-key");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.save).toHaveBeenLastCalledWith("org.sol.secret", "demoSecret", "new-key");
    expect(mocks.save).toHaveBeenCalledTimes(2);
  });

  it("写入失败保留输入，失焦可以重试且不出现保存按钮", async () => {
    mocks.save.mockRejectedValueOnce({ message: "密钥写入失败" });
    await mount();
    await edit("retained-key");
    await vi.advanceTimersByTimeAsync(300);
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("密钥写入失败");
    expect(root.querySelector("input")!.value).toBe("retained-key");
    expect(root.querySelector("button")).toBeNull();
    root.querySelector("input")!.dispatchEvent(new FocusEvent("blur"));
    await flush();
    expect(mocks.save).toHaveBeenCalledTimes(2);
    expect(root.querySelector('[role="alert"]')).toBeNull();
  });

  it("清空已输入的密钥后自动移除，不能将密钥混入普通配置", async () => {
    await mount();
    await edit("saved-key");
    await vi.advanceTimersByTimeAsync(300);
    await edit("");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.remove).toHaveBeenCalledExactlyOnceWith("org.sol.secret", "demoSecret");
    expect(root.querySelector("input")!.value).toBe("");
  });

  it("离开详情时提交尚未到时的最后一次输入", async () => {
    await mount();
    await edit("last-key");
    app!.unmount();
    app = undefined;
    await flush();
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith("org.sol.secret", "demoSecret", "last-key");
  });
});
