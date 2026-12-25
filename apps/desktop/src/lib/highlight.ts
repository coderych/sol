import { compactQuery, findFuzzyMatchIndices, normalizeQuery, type AppMatchKind } from "@sol/core";

export interface HighlightPart {
  text: string;
  match: boolean;
}

const graphemeSegmenter = new Intl.Segmenter("und", { granularity: "grapheme" });
const SEPARATOR_RE = /[\s\-_.·/\\]/;

/** 将规范化匹配位置映射回原始字素，不切断组合音标或代理对。 */
export function highlightParts(
  text: string,
  query: string,
  kind: AppMatchKind = "substring",
): HighlightPart[] {
  if (!text) return [];
  if (!query || kind === "pinyin" || kind === "target") {
    return [{ text, match: false }];
  }
  const needle = Array.from(
    kind === "compact" ? compactQuery(normalizeQuery(query)) : normalizeQuery(query),
  );
  if (!needle.length) {
    return [{ text, match: false }];
  }
  const slots: { char: string; segmentIndex: number; boundary: boolean }[] = [];
  const segments = [...graphemeSegmenter.segment(text)];
  for (let segIdx = 0; segIdx < segments.length; segIdx++) {
    const segment = segments[segIdx]!;
    const rawSeg = segment.segment;
    const prevRaw = segIdx > 0 ? segments[segIdx - 1]!.segment : "";
    const isCamelBoundary =
      segIdx > 0 &&
      rawSeg !== rawSeg.toLowerCase() &&
      rawSeg === rawSeg.toUpperCase() &&
      prevRaw !== prevRaw.toUpperCase() &&
      prevRaw === prevRaw.toLowerCase();
    const normalized = /^\s+$/u.test(rawSeg) ? " " : normalizeQuery(rawSeg);
    let firstInSeg = true;
    for (const char of normalized) {
      if (kind === "compact" && !compactQuery(char)) continue;
      if (char === " " && slots.at(-1)?.char === " ") continue;
      const prevSlot = slots.at(-1);
      const boundary =
        !prevSlot || SEPARATOR_RE.test(prevSlot.char) || (firstInSeg && isCamelBoundary);
      slots.push({ char, segmentIndex: segIdx, boundary });
      firstInSeg = false;
    }
  }
  const matchedSegments = new Set<number>();
  if (kind === "fuzzy") {
    const indices = findFuzzyMatchIndices(
      slots.map((slot) => slot.char),
      needle,
      slots.map((slot) => slot.boundary),
    );
    if (indices) {
      for (const index of indices) {
        matchedSegments.add(slots[index]!.segmentIndex);
      }
    }
  } else {
    const index = slots.findIndex((_, start) =>
      needle.every((char, offset) => slots[start + offset]?.char === char),
    );
    if (index >= 0) {
      for (let offset = 0; offset < needle.length; offset++) {
        matchedSegments.add(slots[index + offset]!.segmentIndex);
      }
    }
  }
  const parts: HighlightPart[] = [];
  for (let segIdx = 0; segIdx < segments.length; segIdx++) {
    const segment = segments[segIdx]!;
    const match = matchedSegments.has(segIdx);
    const last = parts.at(-1);
    if (last?.match === match) last.text += segment.segment;
    else parts.push({ text: segment.segment, match });
  }
  return parts;
}
