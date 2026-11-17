// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import ScreenPicker from "../../components/ScreenPicker.vue";
import type { PickerSetup } from "../screen-selection.js";
const mocks = vi.hoisted(() => ({ invoke: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
const display = {
  id: "display",
  kind: "display" as const,
  name: "Left display",
  bounds: { x: -1920, y: -120, width: 1920, height: 1080 },
  scaleFactor: 2,
};
let app: App | undefined;
let container: HTMLDivElement;
async function mount(mode: PickerSetup["mode"], overrides: Partial<PickerSetup> = {}) {
  const setup: PickerSetup = {
    mode,
    display,
    english: false,
    sources: [
      display,
      {
        id: "window",
        kind: "window",
        name: "Window",
        bounds: { x: -1500, y: 0, width: 500, height: 400 },
        scaleFactor: 2,
      },
    ],
    ...overrides,
  };
  app = createApp(ScreenPicker, { setup });
  app.mount(container);
  await nextTick();
  await nextTick();
  return container.querySelector("main")!;
}
beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.invoke.mockResolvedValue(undefined);
  Object.defineProperty(window, "innerWidth", { value: 960, writable: true, configurable: true });
  Object.defineProperty(window, "innerHeight", { value: 540, writable: true, configurable: true });
  container = document.createElement("div");
  document.body.append(container);
});
afterEach(() => {
  app?.unmount();
  app = undefined;
  container.remove();
});
describe("host capture picker interaction", () => {
  it("maps preview drags and selection outlines inside the letterboxed image", async () => {
    Object.defineProperty(window, "innerWidth", { value: 900, writable: true, configurable: true });
    Object.defineProperty(window, "innerHeight", {
      value: 600,
      writable: true,
      configurable: true,
    });
    const source = {
      ...display,
      coordinateSpace: "source" as const,
      bounds: { x: 0, y: 0, width: 600, height: 1200 },
    };
    const root = await mount("region", {
      display: source,
      sources: [source],
      preview: "data:image/png;base64,test",
    });
    const preview = container.querySelector<HTMLImageElement>("img")!;
    expect([
      preview.style.left,
      preview.style.top,
      preview.style.width,
      preview.style.height,
    ]).toEqual(["300px", "0px", "300px", "600px"]);
    root.setPointerCapture = vi.fn();
    root.dispatchEvent(
      new PointerEvent("pointerdown", { clientX: 350, clientY: 100, button: 0, bubbles: true }),
    );
    root.dispatchEvent(
      new PointerEvent("pointerup", { clientX: 550, clientY: 500, button: 0, bubbles: true }),
    );
    await nextTick();
    const outline = container.querySelector<HTMLDivElement>(".capture-outline")!;
    expect([
      outline.style.left,
      outline.style.top,
      outline.style.width,
      outline.style.height,
    ]).toEqual(["350px", "100px", "200px", "400px"]);
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await nextTick();
    expect(mocks.invoke).toHaveBeenLastCalledWith("screen_picker", {
      action: "select",
      selection: {
        sourceId: "display",
        mode: "region",
        rect: { x: 100, y: 200, width: 400, height: 800 },
      },
    });
  });
  it("lets the keyboard create, move, resize and submit physical coordinates", async () => {
    const root = await mount("region");
    expect(mocks.invoke).toHaveBeenCalledWith("screen_picker", { action: "ready" });
    for (const event of [
      new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }),
      new KeyboardEvent("keydown", { key: "ArrowRight", ctrlKey: true, bubbles: true }),
      new KeyboardEvent("keydown", { key: "ArrowDown", shiftKey: true, bubbles: true }),
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
    ])
      root.dispatchEvent(event);
    await nextTick();
    expect(mocks.invoke).toHaveBeenLastCalledWith("screen_picker", {
      action: "select",
      selection: {
        sourceId: "display",
        mode: "region",
        rect: { x: -1439, y: 160, width: 961, height: 540 },
      },
    });
    expect(container.querySelector("output")?.textContent).toBe("961 × 540 px");
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
  });
  it("cancels with Esc without submitting the displayed full-screen selection", async () => {
    const root = await mount("display");
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await nextTick();
    expect(mocks.invoke).toHaveBeenLastCalledWith("screen_picker", {
      action: "cancel",
      selection: null,
    });
  });
  it("selects the full window from keyboard navigation", async () => {
    const root = await mount("window");
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await nextTick();
    expect(mocks.invoke).toHaveBeenLastCalledWith("screen_picker", {
      action: "select",
      selection: {
        sourceId: "window",
        mode: "window",
        rect: { x: -1500, y: 0, width: 500, height: 400 },
      },
    });
  });
  it("keeps cancellation available when the host rejects a stale selection", async () => {
    const root = await mount("display");
    mocks.invoke.mockRejectedValueOnce({ code: "TARGET_UNAVAILABLE" });
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await nextTick();
    await nextTick();
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("选择已失效");
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(mocks.invoke).toHaveBeenLastCalledWith("screen_picker", {
      action: "cancel",
      selection: null,
    });
  });
});
