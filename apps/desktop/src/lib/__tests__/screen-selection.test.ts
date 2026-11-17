import { describe, expect, it } from "vite-plus/test";
import {
  draggedRegion,
  imageViewport,
  intersects,
  moveRegion,
  physicalPoint,
} from "../screen-selection.js";
const bounds = { x: -1920, y: -120, width: 1920, height: 1080 };
describe("screen selection physical coordinates", () => {
  it("preserves the preview aspect ratio with horizontal and vertical letterboxing", () => {
    expect(imageViewport(bounds, { width: 900, height: 600 })).toEqual({
      x: 0,
      y: 46.875,
      width: 900,
      height: 506.25,
    });
    const portrait = { x: 0, y: 0, width: 600, height: 1200 };
    const area = imageViewport(portrait, { width: 900, height: 600 });
    expect(area).toEqual({ x: 300, y: 0, width: 300, height: 600 });
    expect(physicalPoint(portrait, { x: 450 - area.x, y: 300 - area.y }, area)).toEqual({
      x: 300,
      y: 600,
    });
  });
  it("uses each display's own viewport ratio and preserves negative origins", () => {
    expect(physicalPoint(bounds, { x: 480, y: 270 }, { width: 960, height: 540 })).toEqual({
      x: -960,
      y: 420,
    });
    expect(physicalPoint(bounds, { x: -20, y: 600 }, { width: 960, height: 540 })).toEqual({
      x: -1920,
      y: 960,
    });
    expect(physicalPoint(bounds, { x: 0.75, y: 0.75 }, { width: 960, height: 540 })).toEqual({
      x: -1919,
      y: -119,
    });
  });
  it("normalizes reversed drags and rejects empty regions", () => {
    expect(draggedRegion({ x: -10, y: 20 }, { x: -50, y: -20 })).toEqual({
      x: -50,
      y: -20,
      width: 40,
      height: 40,
    });
    expect(draggedRegion({ x: 5, y: 5 }, { x: 5, y: 10 })).toBeNull();
  });
  it("keeps keyboard movement and resizing within physical display bounds", () => {
    const rect = { x: -100, y: 900, width: 100, height: 60 };
    expect(moveRegion(rect, bounds, 10, 10, false)).toEqual(rect);
    expect(moveRegion(rect, bounds, -3000, -3000, false)).toEqual({ ...rect, x: -1920, y: -120 });
    expect(moveRegion(rect, bounds, 100, 100, true)).toEqual(rect);
    expect(moveRegion(rect, bounds, -200, -200, true)).toEqual({ ...rect, width: 1, height: 1 });
  });
  it("offers windows that intersect this display without counting touching edges", () => {
    expect(intersects({ x: -100, y: 0, width: 300, height: 200 }, bounds)).toBe(true);
    expect(intersects({ x: 0, y: 0, width: 300, height: 200 }, bounds)).toBe(false);
  });
});
