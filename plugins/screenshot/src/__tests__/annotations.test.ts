import { describe, expect, it } from "vite-plus/test";
import {
  getAnnotationHandles,
  hitTestAnnotation,
  hitTestHandle,
  moveAnnotation,
  reshapeAnnotation,
  type CanvasAnnotation,
} from "../lib/annotations";

describe("annotation hit-testing and manipulation", () => {
  const rect: CanvasAnnotation = {
    id: "r1",
    kind: "rect",
    x: 100,
    y: 100,
    width: 120,
    height: 80,
    color: "#EF4444",
    strokeWidth: 4,
    filled: false,
  };

  const arrow: CanvasAnnotation = {
    id: "a1",
    kind: "arrow",
    from: { x: 20, y: 20 },
    to: { x: 120, y: 20 },
    color: "#3B82F6",
    strokeWidth: 4,
  };

  const text: CanvasAnnotation = {
    id: "t1",
    kind: "text",
    x: 300,
    y: 200,
    text: "Hello Sol",
    color: "#EF4444",
    fontSize: 18,
    fontWeight: 400,
  };

  it("hits rect border and misses hollow center", () => {
    expect(hitTestAnnotation([rect], { x: 100, y: 140 })?.id).toBe("r1");
    expect(hitTestAnnotation([rect], { x: 160, y: 140 })).toBeNull();
  });

  it("hits arrow shaft and text bounds", () => {
    expect(hitTestAnnotation([arrow, text], { x: 70, y: 22 })?.id).toBe("a1");
    expect(hitTestAnnotation([arrow, text], { x: 310, y: 210 })?.id).toBe("t1");
  });

  it("returns 8 handles for rect and 2 endpoint handles for arrow", () => {
    expect(getAnnotationHandles(rect)).toHaveLength(8);
    expect(getAnnotationHandles(arrow)).toHaveLength(2);
    expect(hitTestHandle(rect, { x: 220, y: 180 })?.id).toBe("se");
    expect(hitTestHandle(arrow, { x: 120, y: 20 })?.id).toBe("end");
  });

  it("moves and reshapes annotations cleanly", () => {
    const moved = moveAnnotation(text, 15, -10);
    expect(moved.kind === "text" && moved.x === 315 && moved.y === 190).toBe(true);

    const resized = reshapeAnnotation(
      rect,
      "se",
      { x: 220, y: 180 },
      { x: 260, y: 210 },
      1920,
      1080,
      false,
    );
    expect(resized.kind === "rect" && resized.width === 160 && resized.height === 110).toBe(true);

    const repointed = reshapeAnnotation(
      arrow,
      "end",
      { x: 120, y: 20 },
      { x: 200, y: 25 },
      1920,
      1080,
      true,
    );
    expect(repointed.kind === "arrow" && Math.round(repointed.to.y) === 20).toBe(true);
  });
});
