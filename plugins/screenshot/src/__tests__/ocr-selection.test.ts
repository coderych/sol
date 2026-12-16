import { describe, expect, it } from "vite-plus/test";
import type { OcrBlock } from "@sol/sdk";
import {
  buildOcrLines,
  computeHighlightRects,
  extractSelectedText,
  hitTestCharPos,
  hitTestWord,
  mergeSelectionRanges,
  normalizeRange,
  selectAllRange,
} from "../lib/ocr-selection";

function block(
  id: string,
  text: string,
  x: number,
  y: number,
  width: number,
  height: number,
): OcrBlock {
  return { id, text, bounds: { x, y, width, height } };
}

describe("ocr-selection", () => {
  it("applies inset offset and scale accurately when building lines", () => {
    const blocks: OcrBlock[] = [
      block("b1", "Hello", 0, 0, 75, 30),
      block("b2", "World", 90, 0, 75, 30),
    ];
    // 1.5x DPI with 6 DIP inset
    const lines = buildOcrLines(blocks, 1.5, 1.5, 6, 6);
    expect(lines).toHaveLength(1);
    expect(lines[0].words).toHaveLength(2);
    expect(lines[0].words[0].left).toBeCloseTo(6, 5);
    expect(lines[0].words[0].top).toBeCloseTo(6, 5);
    expect(lines[0].words[0].width).toBeCloseTo(50, 5);
    expect(lines[0].words[0].height).toBeCloseTo(20, 5);
    expect(lines[0].words[1].left).toBeCloseTo(66, 5);
    expect(lines[0].words[0].separatorAfter).toBe(" ");
  });

  it("omits spaces between adjacent CJK characters and keeps spaces for wide gaps", () => {
    const blocks: OcrBlock[] = [
      block("c1", "你", 10, 10, 16, 18),
      block("c2", "好", 27, 10, 16, 18),
      block("c3", "世界", 80, 10, 32, 18),
    ];
    const lines = buildOcrLines(blocks, 1, 1);
    const all = selectAllRange(lines)!;
    expect(extractSelectedText(lines, [all])).toBe("你好 世界");
  });

  it("resolves drag hit-testing to discrete characters without half-selecting", () => {
    const blocks: OcrBlock[] = [
      block("w1", "Hello", 10, 10, 50, 20),
      block("w2", "World", 70, 10, 50, 20),
    ];
    const lines = buildOcrLines(blocks, 1, 1);

    // Drag from slightly before 'H' to middle of 'd'
    const start = hitTestCharPos(lines, 5, 20)!;
    const end = hitTestCharPos(lines, 115, 20)!;
    const range = normalizeRange(start, end);
    expect(extractSelectedText(lines, [range])).toBe("Hello World");

    // Highlight rect merges contiguous words on the same line into a single continuous bar
    const rects = computeHighlightRects(lines, [range]);
    expect(rects).toHaveLength(1);
    expect(rects[0].left).toBeCloseTo(8.5, 5);
    expect(rects[0].width).toBeCloseTo(113, 5);
  });

  it("supports Ctrl multi-selection across multiple non-adjacent segments and merges overlaps", () => {
    const blocks: OcrBlock[] = [
      block("l0a", "第一段", 10, 10, 48, 18),
      block("l0b", "内容", 60, 10, 32, 18),
      block("l1a", "第二段跳过", 10, 40, 80, 18),
      block("l2a", "第三段", 10, 70, 48, 18),
      block("l2b", "保留", 60, 70, 32, 18),
    ];
    const lines = buildOcrLines(blocks, 1, 1);

    const seg1 = normalizeRange({ lineIdx: 0, charIdx: 0 }, { lineIdx: 0, charIdx: 2 });
    const seg2 = normalizeRange({ lineIdx: 2, charIdx: 0 }, { lineIdx: 2, charIdx: 4 });
    // Pass in reverse order to ensure reading-order sorting
    const merged = mergeSelectionRanges(lines, [seg2, seg1]);
    expect(merged).toHaveLength(2);
    expect(extractSelectedText(lines, merged)).toBe("第一段\n第三段保留");

    // Overlapping segment on line 0 merges cleanly
    const seg1Overlap = normalizeRange({ lineIdx: 0, charIdx: 2 }, { lineIdx: 0, charIdx: 4 });
    const merged2 = mergeSelectionRanges(lines, [seg1, seg1Overlap, seg2]);
    expect(merged2).toHaveLength(2);
    expect(extractSelectedText(lines, merged2)).toBe("第一段内容\n第三段保留");
  });

  it("splits highlight rects on wide horizontal column gaps", () => {
    const blocks: OcrBlock[] = [
      block("col1", "Left", 10, 10, 40, 16),
      block("col2", "Right", 200, 10, 40, 16),
    ];
    const lines = buildOcrLines(blocks, 1, 1);
    const all = selectAllRange(lines)!;
    const rects = computeHighlightRects(lines, [all]);
    expect(rects).toHaveLength(2);
  });

  it("hit-tests words directly for double-click and Ctrl+click", () => {
    const blocks: OcrBlock[] = [
      block("w1", "Alpha", 10, 10, 40, 18),
      block("w2", "Beta", 60, 10, 36, 18),
    ];
    const lines = buildOcrLines(blocks, 1, 1);
    expect(hitTestWord(lines, 25, 18)?.text).toBe("Alpha");
    expect(hitTestWord(lines, 75, 18)?.text).toBe("Beta");
    expect(hitTestWord(lines, 150, 18)).toBeNull();
  });
});
