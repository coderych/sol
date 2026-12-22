import { describe, expect, it } from "vite-plus/test";
import {
  buildSnapWindows,
  clampDipRect,
  computeToolbarLayout,
  constrainPoint,
  findDisplayAtPoint,
  findSnapWindowAt,
  interpolateDipRect,
  isSameDipRect,
  matchDisplaySource,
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

  it("keeps the toolbar inside the work area with a bottom or side Dock", () => {
    const selection = { left: 0, top: 25, width: 1440, height: 805 };
    const area = { left: 0, top: 25, width: 1440, height: 805 };
    const bottom = computeToolbarLayout(selection, 1440, 900, 572, 44, 42, area);
    expect(bottom.top + 44).toBeLessThanOrEqual(820);
    const side = computeToolbarLayout(selection, 1440, 900, 572, 44, 42, {
      ...area,
      width: 1360,
    });
    expect(side.left + 572).toBeLessThanOrEqual(1350);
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

  it("locates the display under cursor and matches its capture source and snap windows", () => {
    const displays = [
      {
        id: "d0",
        primary: true,
        bounds: { x: 0, y: 0, width: 1920, height: 1080 },
        scaleFactor: 2,
      },
      {
        id: "d1",
        primary: false,
        bounds: { x: 1920, y: 248, width: 1280, height: 832 },
        scaleFactor: 2,
      },
    ];
    const sources = [
      {
        id: "src-0",
        kind: "display" as const,
        name: "Display 0",
        bounds: { x: 0, y: 0, width: 3840, height: 2160 },
      },
      {
        id: "src-1",
        kind: "display" as const,
        name: "Display 1",
        bounds: { x: 3840, y: 496, width: 2560, height: 1664 },
      },
      {
        id: "win-1",
        kind: "window" as const,
        name: "Editor",
        bounds: { x: 4040, y: 696, width: 1200, height: 800 },
      },
    ];

    const disp = findDisplayAtPoint(displays, { x: 2200, y: 500 });
    expect(disp?.id).toBe("d1");
    const matched = matchDisplaySource(disp!, sources);
    expect(matched?.id).toBe("src-1");
    expect(buildSnapWindows(disp!, matched!, sources, ["截图"])).toEqual([
      { id: "win-1", title: "Editor", left: 100, top: 100, width: 600, height: 400 },
      { id: "src-1:desktop", title: "桌面", left: 0, top: 0, width: 1280, height: 832 },
    ]);
  });

  it("snaps to desktop fallback on empty area and interpolates snap transitions smoothly", () => {
    const disp = {
      id: "d0",
      primary: true,
      bounds: { x: 0, y: 0, width: 1470, height: 956 },
      scaleFactor: 2,
    };
    const src = {
      id: "disp-0",
      kind: "display" as const,
      name: "Display 0",
      bounds: { x: 0, y: 0, width: 2940, height: 1912 },
    };
    const wins = buildSnapWindows(disp, src, [src], ["截图"]);
    expect(findSnapWindowAt(wins, 10, 10)).toEqual({
      id: "disp-0:desktop",
      title: "桌面",
      left: 0,
      top: 0,
      width: 1470,
      height: 956,
    });
    const a = { left: 100, top: 100, width: 200, height: 100 };
    const b = { left: 0, top: 0, width: 1000, height: 500 };
    expect(isSameDipRect(a, { ...a })).toBe(true);
    expect(isSameDipRect(a, b)).toBe(false);
    expect(interpolateDipRect(a, b, 0)).toEqual(a);
    expect(interpolateDipRect(a, b, 1)).toEqual(b);
    const mid = interpolateDipRect(a, b, 0.5);
    // easeOutCubic(0.5) = 0.875
    expect(mid.left).toBeCloseTo(12.5, 4);
    expect(mid.width).toBeCloseTo(900, 4);
  });
});
