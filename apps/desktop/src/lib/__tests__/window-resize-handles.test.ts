// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, type App } from "vue";
import WindowResizeHandles from "../../components/WindowResizeHandles.vue";

const native = vi.hoisted(() => ({ startResizeDragging: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => native,
}));

const directions: Record<string, string> = {
  north: "North",
  south: "South",
  west: "West",
  east: "East",
  "north-west": "NorthWest",
  "north-east": "NorthEast",
  "south-west": "SouthWest",
  "south-east": "SouthEast",
};
const cursors: Record<string, string> = {
  north: "cursor-n-resize",
  south: "cursor-s-resize",
  west: "cursor-w-resize",
  east: "cursor-e-resize",
  "north-west": "cursor-nw-resize",
  "north-east": "cursor-ne-resize",
  "south-west": "cursor-sw-resize",
  "south-east": "cursor-se-resize",
};

let app: App | undefined;
let root: HTMLDivElement | undefined;

function mount(): HTMLDivElement {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(WindowResizeHandles);
  app.mount(root);
  return root;
}

function zone(element: HTMLElement, name: string): HTMLElement {
  return element.querySelector<HTMLElement>(`[data-window-resize="${name}"]`)!;
}

afterEach(() => {
  app?.unmount();
  root?.remove();
  app = undefined;
  root = undefined;
  native.startResizeDragging.mockClear();
});

it("renders eight edge and corner zones with resize cursors", () => {
  const element = mount();
  expect(Object.keys(directions).map((name) => zone(element, name))).toHaveLength(8);
  for (const [name, cursor] of Object.entries(cursors)) {
    expect(zone(element, name).className, name).toContain(cursor);
  }
});

it("starts the matching native resize drag on primary pointer down", () => {
  const element = mount();
  for (const [name, direction] of Object.entries(directions)) {
    zone(element, name).dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0 }));
    expect(native.startResizeDragging, name).toHaveBeenLastCalledWith(direction);
  }
  expect(native.startResizeDragging).toHaveBeenCalledTimes(8);
});

it("ignores non-primary buttons", () => {
  const element = mount();
  zone(element, "south-east").dispatchEvent(
    new MouseEvent("pointerdown", { bubbles: true, button: 2 }),
  );
  expect(native.startResizeDragging).not.toHaveBeenCalled();
});
