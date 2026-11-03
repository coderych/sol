// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import AppHeader from "../../components/AppHeader.vue";
import { setLanguage } from "../../composables/use-i18n.js";
import type { HeaderContext } from "../header-context.js";

vi.mock("@/lib/host", () => ({
  host: { windowSetBlurSuppressed: async () => {} },
}));
vi.mock("@/components/EntityIcon.vue", () => ({ default: { render: () => null } }));
vi.mock("@sol/ui", () => {
  const slot = { template: "<div><slot /></div>" };
  return {
    DropdownMenu: slot,
    DropdownMenuContent: slot,
    DropdownMenuItem: slot,
    DropdownMenuLabel: { template: "<div data-menu-label><slot /></div>" },
    DropdownMenuSeparator: slot,
    DropdownMenuTrigger: slot,
  };
});

let app: App;
let root: HTMLDivElement;

beforeEach(() => {
  setLanguage("zh-CN");
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  root = document.createElement("div");
  document.body.append(root);
  const context: HeaderContext = {
    name: "Sol",
    iconUrl: null,
    presentation: "embedded",
    subInput: null,
    actions: [
      { id: "separate", label: "", group: "window" },
      { id: "reload", label: "", group: "context" },
      { id: "about", label: "", group: "app" },
    ],
  };
  app = createApp(AppHeader, { context });
  app.mount(root);
});

afterEach(() => {
  app.unmount();
  root.remove();
  setLanguage("zh-CN");
  vi.unstubAllGlobals();
});

it("更多菜单分组使用真实词典，并在切换语言后更新", async () => {
  for (const locale of ["zh-CN", "en-US", "zh-CN"] as const) {
    setLanguage(locale);
    await nextTick();
    expect(
      [...root.querySelectorAll("[data-menu-label]")].map((label) => label.textContent),
    ).toEqual(
      locale === "zh-CN" ? ["窗口", "上下文", "应用"] : ["Window", "Context", "Application"],
    );
  }
});
