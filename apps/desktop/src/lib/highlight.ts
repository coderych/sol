import { compactQuery, normalizeQuery, type AppMatchKind } from "@sol/core";

export interface HighlightPart {
  text: string;
  match: boolean;
}

const graphemeSegmenter = new Intl.Segmenter("und", { granularity: "grapheme" });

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
  const slots: { char: string; segmentIndex: number }[] = [];
  const segments = [...graphemeSegmenter.segment(text)];
  for (let segIdx = 0; segIdx < segments.length; segIdx++) {
    const segment = segments[segIdx]!;
    const normalized = /^\s+$/u.test(segment.segment) ? " " : normalizeQuery(segment.segment);
    for (const char of normalized) {
      if (kind === "compact" && !compactQuery(char)) continue;
      if (char === " " && slots.at(-1)?.char === " ") continue;
      slots.push({ char, segmentIndex: segIdx });
    }
  }
  const matchedSegments = new Set<number>();
  if (kind === "fuzzy") {
    let cursor = 0;
    for (let index = 0; index < slots.length; index++) {
      if (slots[index]!.char === needle[cursor]) {
        matchedSegments.add(slots[index]!.segmentIndex);
        cursor++;
        if (cursor === needle.length) break;
      }
    }
    if (cursor !== needle.length) matchedSegments.clear();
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
