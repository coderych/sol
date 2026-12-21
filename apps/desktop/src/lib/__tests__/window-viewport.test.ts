// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import { useWindowViewport } from "../../composables/use-window-viewport.js";

const native = vi.hoisted(() => ({
  size: { width: 1260, height: 980 },
  scale: 1.75,
  resize: null as null | (() => void),
  unlisten: vi.fn(),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    innerSize: async () => native.size,
    scaleFactor: async () => native.scale,
    onResized: async (callback: () => void) => {
      native.resize = callback;
      return native.unlisten;
    },
  }),
}));
let app: App;
let root: HTMLDivElement;
const flush = async () => {
  for (let i = 0; i < 8; i++) await nextTick();
};
afterEach(() => {
  app.unmount();
  root.remove();
  document.documentElement.removeAttribute("style");
  vi.unstubAllGlobals();
});

it("keeps the full border within the physical client area across fractional DPI and resize", async () => {
  vi.stubGlobal("devicePixelRatio", native.scale);
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({
    setup() {
      useWindowViewport();
      return () => null;
    },
  });
  app.mount(root);
  await flush();
  expect(document.documentElement.style.width).toBe("720px");
  expect(document.documentElement.style.height).toBe("560px");
  native.size = { width: 1350, height: 930 };
  native.scale = 1.5;
  vi.stubGlobal("devicePixelRatio", native.scale);
  native.resize!();
  await flush();
  expect(document.documentElement.style.width).toBe("900px");
  expect(document.documentElement.style.height).toBe("620px");
});

it.each([2.1875, 1.75])(
  "keeps 100% when viewport fits inside physical client area at scale %d",
  async (scale) => {
    native.size = { width: 1575, height: 1085 };
    native.scale = 1.75;
    vi.stubGlobal("devicePixelRatio", scale);
    vi.stubGlobal("innerWidth", 720);
    vi.stubGlobal("innerHeight", 496);
    root = document.createElement("div");
    document.body.append(root);
    app = createApp({
      setup() {
        useWindowViewport();
        return () => null;
      },
    });
    app.mount(root);
    await flush();
    expect(document.documentElement.style.width).toBe("100%");
    expect(document.documentElement.style.height).toBe("100%");

    vi.stubGlobal("devicePixelRatio", 1.75);
    vi.stubGlobal("innerWidth", 900);
    vi.stubGlobal("innerHeight", 620);
    window.dispatchEvent(new Event("resize"));
    await flush();
    expect(document.documentElement.style.width).toBe("100%");
    expect(document.documentElement.style.height).toBe("100%");
  },
);
