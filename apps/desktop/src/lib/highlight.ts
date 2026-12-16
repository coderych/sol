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
  const slots: { char: string; start: number; end: number }[] = [];
  const segments = [...graphemeSegmenter.segment(text)];
  for (const segment of segments) {
    const normalized = /^\s+$/u.test(segment.segment) ? " " : normalizeQuery(segment.segment);
    for (const char of normalized) {
      if (kind === "compact" && !compactQuery(char)) continue;
      if (char === " " && slots.at(-1)?.char === " ") continue;
      slots.push({ char, start: segment.index, end: segment.index + segment.segment.length });
    }
  }
  const needle = Array.from(
    kind === "compact" ? compactQuery(normalizeQuery(query)) : normalizeQuery(query),
  );
  const matched = new Set<number>();
  if (needle.length && kind !== "pinyin" && kind !== "target") {
    if (kind === "fuzzy") {
      let cursor = 0;
      slots.forEach((slot, index) => {
        if (slot.char === needle[cursor]) {
          matched.add(index);
          cursor++;
        }
      });
      if (cursor !== needle.length) matched.clear();
    } else {
      const index = slots.findIndex((_, start) =>
        needle.every((char, offset) => slots[start + offset]?.char === char),
      );
      if (index >= 0) needle.forEach((_, offset) => matched.add(index + offset));
    }
  }
  const parts: HighlightPart[] = [];
  for (const segment of segments) {
    const match = [...matched].some(
      (index) => slots[index]!.start <= segment.index && segment.index < slots[index]!.end,
    );
    const last = parts.at(-1);
    if (last?.match === match) last.text += segment.segment;
    else parts.push({ text: segment.segment, match });
  }
  return parts;
}
