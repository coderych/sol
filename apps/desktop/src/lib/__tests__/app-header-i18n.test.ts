// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, type App } from "vue";
import AppHeader from "../../components/AppHeader.vue";
import { setLanguage, useI18n } from "../../composables/use-i18n.js";
import type { HeaderContext } from "../header-context.js";

vi.mock("@/components/EntityIcon.vue", () => ({ default: { render: () => null } }));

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
  app = createApp({
    setup() {
      const { t } = useI18n();
      return () => {
        const context: HeaderContext = {
          name: "Sol",
          iconUrl: null,
          presentation: "embedded",
          subInput: null,
          actions: [{ id: "separate", label: t("more.separate"), icon: "separate" }],
        };
        return h(AppHeader, { context });
      };
    },
  });
  app.mount(root);
});

afterEach(() => {
  app.unmount();
  root.remove();
  setLanguage("zh-CN");
  vi.unstubAllGlobals();
});

it("直接操作按钮的无障碍名称和提示随语言切换更新", async () => {
  for (const locale of ["zh-CN", "en-US", "zh-CN"] as const) {
    setLanguage(locale);
    await nextTick();
    const labels = locale === "zh-CN" ? ["分离窗口"] : ["Separate window"];
    const buttons = [...root.querySelectorAll<HTMLButtonElement>("button[title]")];
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual(labels);
    expect(buttons.map((button) => button.title)).toEqual(labels);
    expect(root.querySelector('[aria-haspopup="menu"]')).toBeNull();
  }
});
