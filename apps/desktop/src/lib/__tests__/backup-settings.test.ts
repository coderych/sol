// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import { dismissToast, useToasts } from "../../composables/use-toast.js";
import BackupSettings from "../../components/settings/BackupSettings.vue";

const toasts = useToasts();

const mocks = vi.hoisted(() => ({
  backupsStatus: vi.fn(),
  backupsPick: vi.fn(),
  backupsExport: vi.fn(),
  backupsPrepare: vi.fn(),
  backupsDiscard: vi.fn(),
  backupsSchedule: vi.fn(),
}));
vi.mock("@/lib/host", () => ({ host: mocks, asHostError: (cause: unknown) => cause }));
let app: App | undefined;
let root: HTMLDivElement;
const flush = async () => {
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
};
function button(text: string) {
  return [...root.querySelectorAll("button")].find((button) => button.textContent?.includes(text))!;
}
async function mount() {
  app = createApp(BackupSettings);
  app.mount(root);
  await flush();
}
beforeEach(() => {
  vi.resetAllMocks();
  root = document.createElement("div");
  document.body.append(root);
  mocks.backupsStatus.mockResolvedValue({
    queued: false,
    outcome: null,
    message: null,
    snapshotPath: null,
    skippedPlugins: [],
  });
  mocks.backupsPick.mockResolvedValue("C:/backup.zip");
  mocks.backupsPrepare.mockResolvedValue({
    token: "preview",
    appVersion: "0.1.0",
    createdAt: 1000,
    files: 4,
    plugins: 1,
    assets: 1,
    skippedPlugins: [],
  });
});
afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  for (const toast of toasts.items.value) {
    dismissToast(toast.id);
  }
});
describe("备份与恢复界面", () => {
  it("选择文件只预览，用户排队后显示重启提示并能取消任务", async () => {
    await mount();
    button("选择恢复备份").click();
    await flush();
    expect(root.textContent).toContain("1 个插件");
    expect(mocks.backupsSchedule).not.toHaveBeenCalled();
    mocks.backupsSchedule.mockResolvedValue({
      queued: true,
      outcome: "pending",
      message: "下次启动恢复",
      snapshotPath: null,
      skippedPlugins: [],
    });
    button("下次启动恢复").click();
    await flush();
    expect(mocks.backupsSchedule).toHaveBeenCalledWith("preview");
    expect(root.querySelector('[role="status"]')?.textContent).toContain("下次启动恢复");
    button("取消待恢复任务").click();
    await flush();
    expect(mocks.backupsStatus).toHaveBeenLastCalledWith(true);
    expect(mocks.backupsDiscard).not.toHaveBeenCalled();
  });
  it("保存取消不导出，保存失败明确显示原因", async () => {
    await mount();
    mocks.backupsPick.mockResolvedValueOnce(null);
    button("导出备份").click();
    await flush();
    expect(mocks.backupsExport).not.toHaveBeenCalled();
    mocks.backupsExport.mockRejectedValueOnce({ message: "目标已存在" });
    button("导出备份").click();
    await flush();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("目标已存在");
  });
  it("页面关闭期间返回的恢复草稿会被丢弃", async () => {
    let finish: (value: unknown) => void = () => {};
    mocks.backupsPrepare.mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    await mount();
    button("选择恢复备份").click();
    await flush();
    app?.unmount();
    app = undefined;
    finish({ token: "late" });
    await flush();
    expect(mocks.backupsDiscard).toHaveBeenCalledWith("late");
    expect(mocks.backupsSchedule).not.toHaveBeenCalled();
  });
  it("恢复完成但跳过旧插件时提示重新安装并保留宿主设置结果", async () => {
    mocks.backupsStatus.mockResolvedValue({
      queued: false,
      outcome: "restored",
      message: "备份已恢复，原数据快照已保留",
      snapshotPath: null,
      skippedPlugins: ["com.sol.legacy"],
    });
    await mount();
    expect(root.querySelector('[data-testid="backup-restored-skipped"]')?.textContent).toContain(
      "1 个旧插件需重新安装",
    );
    expect(root.textContent).toContain("com.sol.legacy");
    expect(root.textContent).toContain("备份已恢复");
  });
  it("预览与导出会提示将被跳过的旧插件配置", async () => {
    mocks.backupsPrepare.mockResolvedValue({
      token: "preview",
      appVersion: "0.1.0",
      createdAt: 1000,
      files: 4,
      plugins: 0,
      assets: 1,
      skippedPlugins: ["com.sol.legacy"],
    });
    await mount();
    button("选择恢复备份").click();
    await flush();
    expect(root.querySelector('[data-testid="backup-preview-skipped"]')?.textContent).toContain(
      "com.sol.legacy",
    );
    mocks.backupsExport.mockResolvedValue({
      path: "C:/backup.zip",
      files: 3,
      bytes: 10,
      skippedPlugins: ["com.sol.legacy"],
    });
    button("导出备份").click();
    await flush();
    expect(
      toasts.items.value.some((toast) => toast.message.includes("已跳过 1 个旧插件配置")),
    ).toBe(true);
  });
});
