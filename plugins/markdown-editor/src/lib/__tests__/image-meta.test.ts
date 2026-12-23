import { describe, expect, it } from "vite-plus/test";
import {
  computeResizedDimensions,
  mergeImageMeta,
  parseImageMeta,
  serializeImageMeta,
  updateCropRect,
} from "../image-meta.js";

describe("image-meta", () => {
  it("keeps empty or plain title untouched", () => {
    expect(parseImageMeta("")).toEqual({});
    expect(parseImageMeta("普通标题")).toEqual({ title: "普通标题" });
    expect(serializeImageMeta({})).toBe("");
    expect(serializeImageMeta({ align: "left", style: "none" })).toBe("");
    expect(serializeImageMeta({ title: "普通标题" })).toBe("普通标题");
  });

  it("round-trips rich image metadata cleanly", () => {
    const encoded = serializeImageMeta({
      width: 520,
      height: 310,
      align: "center",
      style: "shadow",
      rotate: 90,
      link: "https://example.com/docs?a=1&b=2",
      showCaption: true,
      crop: { x: 0.1, y: 0.2, w: 0.7, h: 0.6 },
      title: "架构图",
    });
    expect(encoded.startsWith("sol-img:")).toBe(true);
    expect(encoded).not.toContain('"');
    expect(parseImageMeta(encoded)).toEqual({
      width: 520,
      height: 310,
      align: "center",
      style: "shadow",
      rotate: 90,
      link: "https://example.com/docs?a=1&b=2",
      showCaption: true,
      crop: { x: 0.1, y: 0.2, w: 0.7, h: 0.6 },
      title: "架构图",
    });
  });

  it("merges partial updates and drops defaults cleanly", () => {
    const step1 = mergeImageMeta("", { width: 480, style: "border", align: "right" });
    expect(parseImageMeta(step1)).toEqual({ width: 480, style: "border", align: "right" });

    const step2 = mergeImageMeta(step1, { style: "none", align: "left", width: undefined });
    expect(step2).toBe("");
  });

  it("clamps crop rect within [0, 1] with minimum size", () => {
    const initial = { x: 0.1, y: 0.1, w: 0.8, h: 0.8 };
    const moved = updateCropRect(initial, "move", 0.5, -0.5);
    expect(moved).toEqual({ x: 0.2, y: 0, w: 0.8, h: 0.8 });

    const shrunk = updateCropRect(initial, "nw", 0.95, 0.95);
    expect(shrunk.w).toBeGreaterThanOrEqual(0.08);
    expect(shrunk.h).toBeGreaterThanOrEqual(0.08);
    expect(shrunk.x + shrunk.w).toBeCloseTo(0.9, 3);
    expect(shrunk.y + shrunk.h).toBeCloseTo(0.9, 3);
  });

  it("computes resized dimensions for corner and edge handles", () => {
    expect(computeResizedDimensions(400, 200, "se", 80, 10, 720)).toEqual({ width: 480 });
    expect(computeResizedDimensions(400, 200, "w", -50, 0, 720)).toEqual({ width: 450 });
    expect(computeResizedDimensions(400, 200, "se", 600, 0, 720)).toEqual({ width: 720 });
    expect(computeResizedDimensions(400, 200, "e", -500, 0, 720)).toEqual({ width: 36 });
  });
});
