import { describe, expect, it } from "vite-plus/test";
import {
  computeMinimapMetrics,
  getPreviewSnippet,
  highlightPreviewLine,
  tokenizeMinimapLine,
  yToEditorScrollTop,
  yToMinimapLine,
} from "../minimap.js";

describe("minimap metrics", () => {
  it("keeps slider pinned to top when scrollTop is 0 and bottom when at max scroll", () => {
    const top = computeMinimapMetrics({
      lineCount: 400,
      canvasHeight: 300,
      viewportHeight: 300,
      scrollTop: 0,
      scrollHeight: 8000,
    });
    expect(top.scrollRatio).toBe(0);
    expect(top.mapScrollTop).toBe(0);
    expect(top.sliderTop).toBe(top.paddingTop);
    expect(top.startLine).toBe(1);

    const bottom = computeMinimapMetrics({
      lineCount: 400,
      canvasHeight: 300,
      viewportHeight: 300,
      scrollTop: 7700,
      scrollHeight: 8000,
    });
    expect(bottom.scrollRatio).toBe(1);
    expect(bottom.sliderTop + bottom.sliderHeight).toBeCloseTo(
      bottom.paddingTop + bottom.visibleMapHeight,
      5,
    );
    expect(bottom.endLine).toBe(400);
  });

  it("maps pointer Y back to line numbers and scroll offsets consistently", () => {
    const metrics = computeMinimapMetrics({
      lineCount: 200,
      canvasHeight: 400,
      viewportHeight: 400,
      scrollTop: 0,
      scrollHeight: 4000,
    });

    expect(yToMinimapLine(metrics.paddingTop, metrics, 200)).toBe(1);
    expect(yToMinimapLine(metrics.paddingTop + 30, metrics, 200)).toBe(11);
    expect(yToEditorScrollTop(metrics.paddingTop, metrics)).toBe(0);
    expect(yToEditorScrollTop(metrics.paddingTop + metrics.visibleMapHeight, metrics)).toBe(
      metrics.maxEditorScroll,
    );
  });

  it("locks slider and hovered line exactly to visible logical lines even with wrapped/padded scrollHeight", () => {
    // 模拟 8344 行文件在 80% 位置（像素占比与逻辑行占比不一致）
    const m = computeMinimapMetrics({
      lineCount: 8344,
      canvasHeight: 636,
      viewportHeight: 636,
      scrollTop: 140000,
      scrollHeight: 180000,
      firstVisibleLine: 6731,
      lastVisibleLine: 6760,
    });
    expect(yToMinimapLine(m.sliderTop + 0.5, m, 8344)).toBe(6731);
    expect(yToMinimapLine(m.sliderTop + m.sliderHeight - 0.5, m, 8344)).toBe(6759);

    // 底部边界（存在底部 padding 导致像素高度多出 64px）
    const bottom = computeMinimapMetrics({
      lineCount: 3599,
      canvasHeight: 636,
      viewportHeight: 636,
      scrollTop: 76582,
      scrollHeight: 77218,
      firstVisibleLine: 3573,
      lastVisibleLine: 3600,
    });
    expect(yToMinimapLine(bottom.sliderTop + 0.5, bottom, 3599)).toBe(3573);
    expect(yToMinimapLine(bottom.sliderTop + bottom.sliderHeight - 0.5, bottom, 3599)).toBe(3599);
  });
});

describe("tokenizeMinimapLine", () => {
  it("detects indentation, keywords, strings, numbers and comments", () => {
    const tokens = tokenizeMinimapLine('  const count = 42; // total "ignored"', "typescript");
    expect(tokens.some((t) => t.kind === "keyword" && t.col === 2)).toBe(true);
    expect(tokens.some((t) => t.kind === "number")).toBe(true);
    expect(tokens.some((t) => t.kind === "comment")).toBe(true);
  });

  it("distinguishes JSON keys from string values", () => {
    const tokens = tokenizeMinimapLine('  "name": "sol"', "json");
    expect(tokens[0]).toMatchObject({ col: 2, kind: "key" });
    expect(tokens[2]).toMatchObject({ kind: "string" });
  });

  it("highlights markdown headings", () => {
    const tokens = tokenizeMinimapLine("## Architecture", "markdown");
    expect(tokens).toEqual([{ col: 0, len: 15, kind: "heading" }]);
  });
});

describe("getPreviewSnippet", () => {
  it("returns bounded lines centered on hovered line", () => {
    const lines = Array.from({ length: 20 }, (_, i) => `line ${i + 1}`);
    const mid = getPreviewSnippet(lines, 10, 2);
    expect(mid.map((l) => l.number)).toEqual([8, 9, 10, 11, 12]);
    expect(mid.find((l) => l.isTarget)?.number).toBe(10);

    const start = getPreviewSnippet(lines, 1, 2);
    expect(start.map((l) => l.number)).toEqual([1, 2, 3, 4, 5]);

    const end = getPreviewSnippet(lines, 20, 2);
    expect(end.map((l) => l.number)).toEqual([16, 17, 18, 19, 20]);
  });
});

describe("highlightPreviewLine", () => {
  it("produces syntax classes matching CodeMirror tokens", () => {
    const segs = highlightPreviewLine("  const total = 42; // sum", "typescript");
    expect(segs.some((s) => s.text === "const" && s.cls === "cm-tok-keyword")).toBe(true);
    expect(segs.some((s) => s.text === "42" && s.cls === "cm-tok-number")).toBe(true);
    expect(segs.some((s) => s.cls === "cm-tok-comment")).toBe(true);

    const jsonSegs = highlightPreviewLine('  "name": "sol"', "json");
    expect(jsonSegs.some((s) => s.text === '"name"' && s.cls === "cm-tok-attr")).toBe(true);
    expect(jsonSegs.some((s) => s.text === '"sol"' && s.cls === "cm-tok-string")).toBe(true);
  });
});
