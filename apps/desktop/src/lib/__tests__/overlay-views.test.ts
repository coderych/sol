// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import ToastOverlayView from "@/components/ToastOverlayView.vue";
import ConfirmWindowView from "@/components/ConfirmWindowView.vue";
import type { HostConfirmPayload, HostToastPayload } from "../host.js";

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (payload?: any) => void>(),
  toastOverlayReady: vi.fn<() => Promise<HostToastPayload[]>>(async () => []),
  toastOverlayResize: vi.fn(async () => {}),
  toastOverlayHide: vi.fn(async () => {}),
  confirmDialogReady: vi.fn<() => Promise<HostConfirmPayload | null>>(async () => null),
  confirmDialogShow: vi.fn(async () => {}),
  confirmDialogResolve: vi.fn(async () => {}),
}));

vi.mock("@/composables/use-i18n", () => ({
  useI18n: () => ({ t: (key: string) => key }),
}));

vi.mock("@/lib/host", () => ({
  host: {
    toastOverlayReady: mocks.toastOverlayReady,
    toastOverlayResize: mocks.toastOverlayResize,
    toastOverlayHide: mocks.toastOverlayHide,
    confirmDialogReady: mocks.confirmDialogReady,
    confirmDialogShow: mocks.confirmDialogShow,
    confirmDialogResolve: mocks.confirmDialogResolve,
  },
  listenHost: async (event: string, handler: (payload?: any) => void) => {
    mocks.listeners.set(event, handler);
    return () => mocks.listeners.delete(event);
  },
}));

let app: App | undefined;
let root: HTMLDivElement | undefined;

afterEach(() => {
  app?.unmount();
  root?.remove();
  mocks.listeners.clear();
  mocks.toastOverlayReady.mockReset().mockResolvedValue([]);
  mocks.toastOverlayResize.mockReset().mockResolvedValue(undefined);
  mocks.toastOverlayHide.mockReset().mockResolvedValue(undefined);
  mocks.confirmDialogReady.mockReset().mockResolvedValue(null);
  mocks.confirmDialogShow.mockReset().mockResolvedValue(undefined);
  mocks.confirmDialogResolve.mockReset().mockResolvedValue(undefined);
  vi.useRealTimers();
});

it("renders queued and pushed toasts and hides overlay after auto-dismiss", async () => {
  vi.useFakeTimers();
  mocks.toastOverlayReady.mockResolvedValueOnce([
    { id: 1, title: "提示", message: "已复制到剪贴板", tone: "success", duration: 2000 },
  ]);
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ToastOverlayView);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.toastOverlayReady).toHaveBeenCalledTimes(1));
  await nextTick();
  expect(root.textContent).toContain("提示");
  expect(root.textContent).toContain("已复制到剪贴板");

  vi.advanceTimersByTime(2000);
  await nextTick();
  vi.advanceTimersByTime(250);
  expect(mocks.toastOverlayHide).toHaveBeenCalledTimes(1);
});

it("renders title-only notifications without an empty message element", async () => {
  mocks.toastOverlayReady.mockResolvedValueOnce([
    { id: 3, title: "仅标题通知", message: "", tone: "info", duration: 3500 },
  ]);
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ToastOverlayView);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.toastOverlayReady).toHaveBeenCalledTimes(1));
  await nextTick();
  expect(root.querySelector(".toast-title")?.textContent).toBe("仅标题通知");
  expect(root.querySelector(".toast-message")).toBeNull();
});

it("keeps duration: 0 toasts persistent until manually dismissed", async () => {
  vi.useFakeTimers();
  mocks.toastOverlayReady.mockResolvedValueOnce([
    { id: 2, title: "常驻", message: "需手动关闭", tone: "warning", duration: 0 },
  ]);
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ToastOverlayView);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.toastOverlayReady).toHaveBeenCalledTimes(1));
  await nextTick();
  vi.advanceTimersByTime(10_000);
  await nextTick();
  expect(root.textContent).toContain("需手动关闭");
  expect(mocks.toastOverlayHide).not.toHaveBeenCalled();

  const close = root.querySelector<HTMLButtonElement>(".toast-close");
  expect(close).not.toBeNull();
  close!.click();
  await nextTick();
  vi.advanceTimersByTime(250);
  expect(mocks.toastOverlayHide).toHaveBeenCalledTimes(1);
});

it("handles destructive confirm keyboard rules safely", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ConfirmWindowView);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.listeners.has("confirm:open")).toBe(true));
  const open = mocks.listeners.get("confirm:open")!;
  open({
    id: 9,
    title: "删除分组",
    message: "此操作不可恢复",
    tone: "destructive",
    code: "rm -rf demo",
    confirmLabel: "删除",
    cancelLabel: "取消",
  });
  await nextTick();

  expect(root.textContent).toContain("删除分组");
  expect(root.textContent).toContain("rm -rf demo");

  // 危险确认下直接按 Enter 不应确认。
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
  expect(mocks.confirmDialogResolve).not.toHaveBeenCalled();

  // Ctrl+Enter 允许确认。
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true }));
  expect(mocks.confirmDialogResolve).toHaveBeenCalledWith(9, true);
});

it("cancels confirm dialog on Escape", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ConfirmWindowView);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.listeners.has("confirm:open")).toBe(true));
  mocks.listeners.get("confirm:open")!({
    id: 10,
    title: "确认执行",
    message: "继续吗？",
    tone: "default",
    confirmLabel: "确定",
    cancelLabel: "取消",
  });
  await nextTick();

  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  expect(mocks.confirmDialogResolve).toHaveBeenCalledWith(10, false);
});

it("measures and shows confirm dialog without waiting for requestAnimationFrame", async () => {
  const rafSpy = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 0);
  const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    width: 480,
    height: 240,
    top: 0,
    left: 0,
    bottom: 240,
    right: 480,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });
  try {
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(ConfirmWindowView);
    app.mount(root);

    await vi.waitFor(() => expect(mocks.listeners.has("confirm:open")).toBe(true));
    mocks.listeners.get("confirm:open")!({
      id: 11,
      title: "删除草稿",
      message: "删除后将无法恢复。",
      tone: "destructive",
      confirmLabel: "删除",
      cancelLabel: "取消",
    });
    await nextTick();

    expect(mocks.confirmDialogShow).toHaveBeenCalledWith(11, 480, 240);
    expect(rafSpy).not.toHaveBeenCalled();
  } finally {
    rafSpy.mockRestore();
    rectSpy.mockRestore();
  }
});
