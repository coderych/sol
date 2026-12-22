import { expect, it } from "vite-plus/test";
import {
  controlBounds,
  toolbarPosition,
  clampHud,
  findDisplayAtPoint,
  interpolateSnapRect,
  isSameSnapRect,
  matchDisplaySource,
} from "../controls";

it("places recording controls above the Dock on a secondary screen", () => {
  const area = controlBounds({
    bounds: { x: -1440, y: -100, width: 1440, height: 900 },
    workArea: { x: -1440, y: -75, width: 1440, height: 800 },
  });
  const rect = { left: 0, top: 25, width: 1440, height: 800 };
  expect(toolbarPosition(area, rect).top).toBe(769);
  expect(clampHud(area, 1400, 890)).toEqual({ x: 1176, y: 763 });
});

it("keeps the toolbar and dragged HUD clear of a left Dock and menu bar", () => {
  const area = controlBounds({
    bounds: { x: 0, y: 0, width: 1440, height: 900 },
    workArea: { x: 80, y: 25, width: 1360, height: 875 },
  });
  expect(clampHud(area, 0, 0)).toEqual({ x: 92, y: 37 });
  expect(toolbarPosition(area, { left: 10, top: 100, width: 600, height: 720 }).top).toBe(830);
});

it("finds the display under cursor and matches its physical capture source", () => {
  const displays = [
    { id: "d0", primary: true, bounds: { x: 0, y: 0, width: 1920, height: 1080 }, scaleFactor: 1 },
    {
      id: "d1",
      primary: false,
      bounds: { x: 1920, y: 0, width: 1280, height: 832 },
      scaleFactor: 2,
    },
  ];
  const sources = [
    { id: "s0", kind: "display" as const, bounds: { x: 0, y: 0, width: 1920, height: 1080 } },
    { id: "s1", kind: "display" as const, bounds: { x: 3840, y: 0, width: 2560, height: 1664 } },
  ];
  const disp = findDisplayAtPoint(displays, { x: 2400, y: 300 });
  expect(disp?.id).toBe("d1");
  expect(matchDisplaySource(disp!, sources)?.id).toBe("s1");
});

it("interpolates and compares snap rects smoothly", () => {
  const from = { left: 100, top: 80, width: 400, height: 300 };
  const to = { left: 0, top: 0, width: 1200, height: 700 };
  expect(isSameSnapRect(from, { ...from })).toBe(true);
  expect(isSameSnapRect(from, to)).toBe(false);
  expect(interpolateSnapRect(from, to, 0)).toEqual(from);
  expect(interpolateSnapRect(from, to, 1)).toEqual(to);
  expect(interpolateSnapRect(from, to, 0.5).width).toBeCloseTo(1100, 4);
});
