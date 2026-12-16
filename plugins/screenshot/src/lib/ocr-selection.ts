import type { OcrBlock } from "@sol/sdk";

export interface OcrCharBox {
  lineIdx: number;
  charIdx: number;
  wordIdx: number;
  char: string;
  left: number;
  right: number;
  top: number;
  height: number;
  /** Separator to append after this character when followed by another selected char on the same line */
  separatorAfter: string;
}

export interface OcrWordBox {
  id: string;
  lineIdx: number;
  wordIdx: number;
  text: string;
  left: number;
  top: number;
  width: number;
  height: number;
  startCharIdx: number;
  endCharIdx: number;
  separatorAfter: string;
}

export interface OcrLine {
  id: string;
  lineIdx: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
  midY: number;
  height: number;
  words: OcrWordBox[];
  chars: OcrCharBox[];
}

export interface OcrCharPos {
  lineIdx: number;
  charIdx: number;
}

export interface OcrSelectionRange {
  start: OcrCharPos;
  end: OcrCharPos;
}

export interface OcrHighlightRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export type TextWidthMeasurer = (text: string, fontSize: number) => number;

export function isCjkChar(ch: string): boolean {
  return /[\u3000-\u9fff\uf900-\ufaff\uff00-\uffef]/.test(ch);
}

export function compareCharPos(a: OcrCharPos, b: OcrCharPos): number {
  if (a.lineIdx !== b.lineIdx) return a.lineIdx - b.lineIdx;
  return a.charIdx - b.charIdx;
}

export function normalizeRange(a: OcrCharPos, b: OcrCharPos): OcrSelectionRange {
  return compareCharPos(a, b) <= 0 ? { start: a, end: b } : { start: b, end: a };
}

/**
 * Group OCR blocks into visual reading lines with exact DIP coordinates
 * and per-character horizontal intervals.
 */
export function buildOcrLines(
  blocks: OcrBlock[],
  scaleX: number,
  scaleY: number,
  offsetX = 0,
  offsetY = 0,
  measureWidth?: TextWidthMeasurer,
): OcrLine[] {
  const sx = Math.max(0.01, scaleX);
  const sy = Math.max(0.01, scaleY);

  const raw = blocks
    .filter((b) => b.text.length > 0)
    .map((block) => {
      const left = offsetX + block.bounds.x / sx;
      const top = offsetY + block.bounds.y / sy;
      const width = Math.max(4, block.bounds.width / sx);
      const height = Math.max(8, block.bounds.height / sy);
      return {
        id: block.id,
        text: block.text,
        left,
        top,
        width,
        height,
        bottom: top + height,
        midY: top + height / 2,
      };
    });

  raw.sort((a, b) => a.top - b.top || a.left - b.left);

  const grouped: {
    top: number;
    bottom: number;
    midY: number;
    height: number;
    items: typeof raw;
  }[] = [];

  for (const item of raw) {
    let bestLine: (typeof grouped)[number] | null = null;
    let bestDist = Infinity;

    for (const line of grouped) {
      const overlap = Math.min(line.bottom, item.bottom) - Math.max(line.top, item.top);
      const minH = Math.min(line.height, item.height);
      const centerDist = Math.abs(line.midY - item.midY);
      const sameLine = overlap >= minH * 0.45 || centerDist <= minH * 0.5;
      if (sameLine && centerDist < bestDist) {
        bestDist = centerDist;
        bestLine = line;
      }
    }

    if (bestLine) {
      bestLine.items.push(item);
      bestLine.top = Math.min(bestLine.top, item.top);
      bestLine.bottom = Math.max(bestLine.bottom, item.bottom);
      bestLine.midY = bestLine.items.reduce((acc, w) => acc + w.midY, 0) / bestLine.items.length;
      bestLine.height = bestLine.bottom - bestLine.top;
    } else {
      grouped.push({
        top: item.top,
        bottom: item.bottom,
        midY: item.midY,
        height: item.height,
        items: [item],
      });
    }
  }

  grouped.sort((a, b) => a.midY - b.midY);

  return grouped.map((line, lineIdx) => {
    line.items.sort((a, b) => a.left - b.left);

    const words: OcrWordBox[] = [];
    const chars: OcrCharBox[] = [];

    for (let wordIdx = 0; wordIdx < line.items.length; wordIdx++) {
      const w = line.items[wordIdx];
      const next = line.items[wordIdx + 1];
      let separatorAfter = "";
      if (next) {
        const lastCh = w.text.slice(-1);
        const firstNext = next.text.slice(0, 1);
        const gap = next.left - (w.left + w.width);
        if (
          (!isCjkChar(lastCh) && !isCjkChar(firstNext)) ||
          gap > Math.min(w.height, next.height) * 0.65
        ) {
          separatorAfter = " ";
        }
      }

      const glyphs = Array.from(w.text);
      const startCharIdx = chars.length;

      // Compute proportional per-character widths normalized to exact w.width
      const fontSize = Math.max(9, w.height * 0.9);
      const rawWeights =
        glyphs.length === 1
          ? [1]
          : glyphs.map((ch) => {
              if (measureWidth) {
                return Math.max(0.5, measureWidth(ch, fontSize));
              }
              return isCjkChar(ch) ? 1.0 : 0.6;
            });
      const totalWeight = rawWeights.reduce((sum, v) => sum + v, 0) || 1;

      let cursorX = w.left;
      for (let i = 0; i < glyphs.length; i++) {
        const isLastInWord = i === glyphs.length - 1;
        const charW = isLastInWord
          ? Math.max(1, w.left + w.width - cursorX)
          : (w.width * rawWeights[i]) / totalWeight;
        const right = isLastInWord ? w.left + w.width : cursorX + charW;
        chars.push({
          lineIdx,
          charIdx: chars.length,
          wordIdx,
          char: glyphs[i],
          left: cursorX,
          right,
          top: w.top,
          height: w.height,
          separatorAfter: isLastInWord ? separatorAfter : "",
        });
        cursorX = right;
      }

      words.push({
        id: w.id,
        lineIdx,
        wordIdx,
        text: w.text,
        left: w.left,
        top: w.top,
        width: w.width,
        height: w.height,
        startCharIdx,
        endCharIdx: chars.length - 1,
        separatorAfter,
      });
    }

    const left = words[0]?.left ?? 0;
    const lastWord = words[words.length - 1];
    const right = lastWord ? lastWord.left + lastWord.width : left;

    return {
      id: `line-${lineIdx}`,
      lineIdx,
      left,
      right,
      top: line.top,
      bottom: line.bottom,
      midY: line.midY,
      height: line.height,
      words,
      chars,
    };
  });
}

/**
 * Directly hit-test a word box at (x, y) with small padding.
 */
export function hitTestWord(lines: OcrLine[], x: number, y: number, pad = 3): OcrWordBox | null {
  for (const line of lines) {
    if (y < line.top - pad || y > line.bottom + pad) continue;
    for (const w of line.words) {
      if (
        x >= w.left - pad &&
        x <= w.left + w.width + pad &&
        y >= w.top - pad &&
        y <= w.top + w.height + pad
      ) {
        return w;
      }
    }
  }
  return null;
}

/**
 * Find the nearest character position for drag-selection anchor/focus.
 * Always resolves to a discrete character index so characters are never half-selected.
 */
export function hitTestCharPos(lines: OcrLine[], x: number, y: number): OcrCharPos | null {
  if (lines.length === 0) return null;

  // 1. Find best matching line: prefer lines containing y (with slight padding)
  let bestLineIdx = -1;
  let bestScore = Infinity;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.chars.length === 0) continue;
    const padY = Math.max(4, line.height * 0.25);
    if (y >= line.top - padY && y <= line.bottom + padY) {
      const horizPenalty = x < line.left ? line.left - x : x > line.right ? x - line.right : 0;
      const score = Math.abs(y - line.midY) + horizPenalty * 0.15;
      if (score < bestScore) {
        bestScore = score;
        bestLineIdx = i;
      }
    }
  }

  // Fallback to closest line vertically
  if (bestLineIdx < 0) {
    let bestVertDist = Infinity;
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      if (line.chars.length === 0) continue;
      const dist = y < line.top ? line.top - y : y > line.bottom ? y - line.bottom : 0;
      if (dist < bestVertDist) {
        bestVertDist = dist;
        bestLineIdx = i;
      }
    }
  }

  if (bestLineIdx < 0) return null;
  const line = lines[bestLineIdx];
  const chars = line.chars;

  if (x <= chars[0].left) {
    return { lineIdx: bestLineIdx, charIdx: 0 };
  }
  if (x >= chars[chars.length - 1].right) {
    return { lineIdx: bestLineIdx, charIdx: chars.length - 1 };
  }

  // Exact containment check first
  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i];
    if (x >= ch.left && x <= ch.right) {
      return { lineIdx: bestLineIdx, charIdx: i };
    }
  }

  // In a gap between two characters -> snap to closer character center
  let nearestIdx = 0;
  let nearestDist = Infinity;
  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i];
    const dist = x < ch.left ? ch.left - x : x > ch.right ? x - ch.right : 0;
    if (dist < nearestDist) {
      nearestDist = dist;
      nearestIdx = i;
    }
  }
  return { lineIdx: bestLineIdx, charIdx: nearestIdx };
}

/**
 * Check if a character position falls inside a normalized range (inclusive).
 */
export function isPosInRange(pos: OcrCharPos, range: OcrSelectionRange): boolean {
  return compareCharPos(pos, range.start) >= 0 && compareCharPos(pos, range.end) <= 0;
}

/**
 * Sort and merge overlapping (or immediately touching within the same line) selection ranges.
 */
export function mergeSelectionRanges(
  lines: OcrLine[],
  ranges: OcrSelectionRange[],
): OcrSelectionRange[] {
  if (ranges.length <= 1) return ranges.map((r) => normalizeRange(r.start, r.end));

  const sorted = ranges
    .map((r) => normalizeRange(r.start, r.end))
    .sort((a, b) => compareCharPos(a.start, b.start) || compareCharPos(a.end, b.end));

  const merged: OcrSelectionRange[] = [sorted[0]];
  for (let i = 1; i < sorted.length; i++) {
    const cur = sorted[i];
    const prev = merged[merged.length - 1];
    const overlaps = compareCharPos(cur.start, prev.end) <= 0;
    const sameLineAdjacent =
      prev.end.lineIdx === cur.start.lineIdx && prev.end.charIdx + 1 === cur.start.charIdx;

    if (overlaps || sameLineAdjacent) {
      if (compareCharPos(cur.end, prev.end) > 0) {
        prev.end = cur.end;
      }
    } else {
      merged.push(cur);
    }
  }
  return merged;
}

/**
 * Compute clean, continuous highlight rectangles for all active selection ranges.
 * Splits into separate rectangles only when there is a large horizontal column gap on the same line.
 */
export function computeHighlightRects(
  lines: OcrLine[],
  ranges: OcrSelectionRange[],
): OcrHighlightRect[] {
  if (lines.length === 0 || ranges.length === 0) return [];

  const merged = mergeSelectionRanges(lines, ranges);
  const rects: OcrHighlightRect[] = [];

  for (const range of merged) {
    const startLine = Math.max(0, range.start.lineIdx);
    const endLine = Math.min(lines.length - 1, range.end.lineIdx);

    for (let l = startLine; l <= endLine; l++) {
      const line = lines[l];
      if (line.chars.length === 0) continue;

      const fromIdx = l === startLine ? Math.max(0, range.start.charIdx) : 0;
      const toIdx =
        l === endLine ? Math.min(line.chars.length - 1, range.end.charIdx) : line.chars.length - 1;
      if (fromIdx > toIdx) continue;

      // Group contiguous characters on the same line, splitting only on wide column gaps
      const maxGap = Math.max(18, line.height * 1.6);
      let runLeft = line.chars[fromIdx].left;
      let runRight = line.chars[fromIdx].right;
      let runTop = line.chars[fromIdx].top;
      let runBottom = line.chars[fromIdx].top + line.chars[fromIdx].height;

      for (let c = fromIdx + 1; c <= toIdx; c++) {
        const ch = line.chars[c];
        if (ch.left - runRight > maxGap) {
          rects.push({
            left: runLeft - 1.5,
            top: runTop - 1.5,
            width: runRight - runLeft + 3,
            height: runBottom - runTop + 3,
          });
          runLeft = ch.left;
          runRight = ch.right;
          runTop = ch.top;
          runBottom = ch.top + ch.height;
        } else {
          runRight = Math.max(runRight, ch.right);
          runTop = Math.min(runTop, ch.top);
          runBottom = Math.max(runBottom, ch.top + ch.height);
        }
      }

      rects.push({
        left: runLeft - 1.5,
        top: runTop - 1.5,
        width: runRight - runLeft + 3,
        height: runBottom - runTop + 3,
      });
    }
  }

  return rects;
}

/**
 * Extract plain text from one or more selection ranges in reading order.
 * Separate multi-selected segments are joined with newlines.
 */
export function extractSelectedText(lines: OcrLine[], ranges: OcrSelectionRange[]): string {
  if (lines.length === 0 || ranges.length === 0) return "";

  const merged = mergeSelectionRanges(lines, ranges);
  const segments: string[] = [];

  for (const range of merged) {
    const startLine = Math.max(0, range.start.lineIdx);
    const endLine = Math.min(lines.length - 1, range.end.lineIdx);
    const lineTexts: string[] = [];

    for (let l = startLine; l <= endLine; l++) {
      const line = lines[l];
      if (line.chars.length === 0) continue;

      const fromIdx = l === startLine ? Math.max(0, range.start.charIdx) : 0;
      const toIdx =
        l === endLine ? Math.min(line.chars.length - 1, range.end.charIdx) : line.chars.length - 1;
      if (fromIdx > toIdx) continue;

      let buf = "";
      for (let c = fromIdx; c <= toIdx; c++) {
        const ch = line.chars[c];
        buf += ch.char;
        if (c < toIdx && ch.separatorAfter) {
          buf += ch.separatorAfter;
        }
      }
      if (buf.length > 0) {
        lineTexts.push(buf);
      }
    }

    if (lineTexts.length > 0) {
      segments.push(lineTexts.join("\n"));
    }
  }

  return segments.join("\n").trim();
}

/**
 * Create a range covering all recognized OCR text.
 */
export function selectAllRange(lines: OcrLine[]): OcrSelectionRange | null {
  let firstLine = -1;
  let lastLine = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].chars.length > 0) {
      if (firstLine < 0) firstLine = i;
      lastLine = i;
    }
  }
  if (firstLine < 0 || lastLine < 0) return null;
  return {
    start: { lineIdx: firstLine, charIdx: 0 },
    end: { lineIdx: lastLine, charIdx: lines[lastLine].chars.length - 1 },
  };
}
