// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import SolApp from "@/App.vue";

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (payload?: any) => void>(),
  sectionReceived: null as string | null,
}));

vi.mock("@/composables/use-window-viewport", () => ({ useWindowViewport() {} }));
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
vi.mock("@/components/SettingsPanel.vue", () => ({
  default: {
    props: ["sectionRequest"],
    template: "<div data-section>{{ sectionRequest?.section }}</div>",
  },
}));

let app: App | undefined;
let root: HTMLDivElement | undefined;

afterEach(() => {
  app?.unmount();
  root?.remove();
  mocks.listeners.clear();
});

it("does not attach dead plugin:toast listener and routes schedules settings section", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SolApp);
  app.mount(root);

  await vi.waitFor(() => expect(mocks.listeners.has("nav:settings-section")).toBe(true));
  expect(mocks.listeners.has("plugin:toast")).toBe(false);

  mocks.listeners.get("nav:settings-section")!("schedules");
  await vi.waitFor(() =>
    expect(root?.querySelector("[data-section]")?.textContent).toBe("schedules"),
  );
  await nextTick();
});
