import { describe, expect, it } from "vite-plus/test";
import {
  clampDipRect,
  computeToolbarLayout,
  constrainPoint,
  findSnapWindowAt,
  normalizeDragRect,
  resizeDipRect,
  rgbToHex,
  toPhysicalRect,
  type SnapWindow,
} from "../lib/geometry";

describe("screenshot geometry helpers", () => {
  it("normalizes drag rect regardless of drag direction", () => {
    expect(normalizeDragRect({ x: 300, y: 200 }, { x: 100, y: 50 })).toEqual({
      left: 100,
      top: 50,
      width: 200,
      height: 150,
    });
  });

  it("clamps rect within viewport bounds with minimum size", () => {
    expect(clampDipRect({ left: -20, top: 900, width: 5, height: 200 }, 1000, 800, 12)).toEqual({
      left: 0,
      top: 600,
      width: 12,
      height: 200,
    });
  });

  it("resizes rect from nw and se corners without inverting", () => {
    const orig = { left: 100, top: 100, width: 200, height: 150 };
    expect(resizeDipRect(orig, "se", 50, -30, 1000, 800)).toEqual({
      left: 100,
      top: 100,
      width: 250,
      height: 120,
    });
    expect(resizeDipRect(orig, "nw", 250, 200, 1000, 800, 20)).toEqual({
      left: 280,
      top: 230,
      width: 20,
      height: 20,
    });
  });

  it("picks the topmost snapped window in z-order", () => {
    const windows: SnapWindow[] = [
      { id: "front", title: "Front", left: 100, top: 100, width: 200, height: 200 },
      { id: "back", title: "Back", left: 50, top: 50, width: 400, height: 400 },
    ];
    expect(findSnapWindowAt(windows, 150, 150)?.id).toBe("front");
    expect(findSnapWindowAt(windows, 60, 60)?.id).toBe("back");
    expect(findSnapWindowAt(windows, 10, 10)).toBeNull();
  });

  it("constrains Shift-drag box to square and line to 45° increments", () => {
    expect(constrainPoint({ x: 10, y: 10 }, { x: 50, y: 25 }, "box")).toEqual({ x: 50, y: 50 });
    const snapped = constrainPoint({ x: 0, y: 0 }, { x: 100, y: 10 }, "angle");
    expect(Math.round(snapped.y)).toBe(0);
    expect(Math.round(snapped.x)).toBe(Math.round(Math.hypot(100, 10)));
  });

  it("positions toolbar below selection by default and flips when near bottom", () => {
    const normal = computeToolbarLayout(
      { left: 100, top: 100, width: 400, height: 200 },
      1920,
      1080,
      560,
    );
    expect(normal.top).toBe(308);
    expect(normal.subBarAbove).toBe(false);

    const nearBottom = computeToolbarLayout(
      { left: 100, top: 800, width: 400, height: 260 },
      1920,
      1080,
      560,
    );
    expect(nearBottom.top).toBeLessThan(800);

    const fullScreen = computeToolbarLayout(
      { left: 0, top: 0, width: 1920, height: 1080 },
      1920,
      1080,
      560,
    );
    expect(fullScreen.top).toBeLessThan(1080);
    expect(fullScreen.subBarAbove).toBe(true);
  });

  it("scales DIP rect to clamped physical pixels and formats RGB to HEX", () => {
    expect(
      toPhysicalRect({ left: 10, top: 20, width: 100, height: 50 }, 1.5, 1.5, 1920, 1080),
    ).toEqual({
      x: 15,
      y: 30,
      width: 150,
      height: 75,
    });
    expect(rgbToHex(15, 165, 255)).toBe("#0FA5FF");
  });
});
