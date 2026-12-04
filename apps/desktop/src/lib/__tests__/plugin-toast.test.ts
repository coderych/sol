// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, type App } from "vue";
import SolApp from "@/App.vue";

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (payload?: any) => void>(),
  showToast: vi.fn(),
}));

vi.mock("@/composables/use-window-viewport", () => ({ useWindowViewport() {} }));
vi.mock("@/composables/use-toast", async () => {
  const { ref } = await import("vue");
  return {
    showToast: mocks.showToast,
    useToasts: () => ({ items: ref([]), dismissToast: vi.fn() }),
  };
});
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isVisible: async () => false,
    onFocusChanged: async () => () => {},
  }),
}));
vi.mock("@/lib/host", () => ({
  host: { settingsSectionGet: async () => null },
  listenHost: async (event: string, handler: (payload?: any) => void) => {
    mocks.listeners.set(event, handler);
    return () => mocks.listeners.delete(event);
  },
}));
vi.mock("@/composables/use-settings", async () => {
  const { ref } = await import("vue");
  return { useSettings: () => ({ snapshot: ref(null), ensureLoaded: async () => {} }) };
});
vi.mock("@/components/SearchPanel.vue", () => ({ default: { template: "<div />" } }));
vi.mock("@/components/SettingsPanel.vue", () => ({ default: { template: "<div />" } }));

let app: App | undefined;
let root: HTMLDivElement | undefined;

afterEach(() => {
  app?.unmount();
  root?.remove();
  mocks.listeners.clear();
  mocks.showToast.mockClear();
});

it("forwards plugin toast events to the host toaster", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.listeners.has("plugin:toast")).toBe(true));
  const onToast = mocks.listeners.get("plugin:toast")!;

  onToast({ message: "插件包已保存", tone: "success" });
  expect(mocks.showToast).toHaveBeenCalledWith("插件包已保存", "success");

  onToast({ message: "失败提示" });
  expect(mocks.showToast).toHaveBeenCalledWith("失败提示", "info");

  onToast({});
  expect(mocks.showToast).toHaveBeenCalledTimes(2);
});
