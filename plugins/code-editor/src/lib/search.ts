export interface ParsedQuickOpen {
  mode: "files" | "commands" | "goto";
  query: string;
  line: number | null;
}

export interface TextSearchOptions {
  caseSensitive?: boolean;
  wholeWord?: boolean;
  regexp?: boolean;
}

export function parseQuickOpenQuery(raw: string): ParsedQuickOpen {
  const trimmed = raw.trim();
  if (trimmed.startsWith(">")) {
    return { mode: "commands", query: trimmed.slice(1).trim(), line: null };
  }
  if (trimmed.startsWith(":")) {
    const parsed = Number.parseInt(trimmed.slice(1).trim(), 10);
    return {
      mode: "goto",
      query: trimmed.slice(1).trim(),
      line: Number.isFinite(parsed) && parsed > 0 ? parsed : null,
    };
  }
  const colonIdx = trimmed.lastIndexOf(":");
  if (colonIdx > 0) {
    const suffix = trimmed.slice(colonIdx + 1).trim();
    if (/^\d+$/.test(suffix)) {
      const line = Number.parseInt(suffix, 10);
      return {
        mode: "files",
        query: trimmed.slice(0, colonIdx).trim(),
        line: line > 0 ? line : null,
      };
    }
  }
  return { mode: "files", query: trimmed, line: null };
}

/**
 * 轻量模糊匹配评分：按顺序命中所有查询字符，对词边界、连续命中与文件名匹配加权。
 * 不匹配返回 null。
 */
export function scoreFuzzyMatch(query: string, target: string): number | null {
  const q = query.trim().toLowerCase();
  if (!q) return 0;
  const t = target.toLowerCase();
  let qi = 0;
  let score = 0;
  let streak = 0;
  const lastSlash = Math.max(t.lastIndexOf("/"), t.lastIndexOf("\\"));

  for (let ti = 0; ti < t.length && qi < q.length; ti += 1) {
    if (t[ti] === q[qi]) {
      score += 10;
      if (ti > lastSlash) score += 8;
      if (ti === 0 || "/\\-_ .".includes(t[ti - 1]!)) score += 14;
      if (streak > 0) score += 12 + streak * 3;
      streak += 1;
      qi += 1;
    } else {
      streak = 0;
    }
  }
  if (qi < q.length) return null;
  // 偏向更短、更贴近目标名称的命中
  return score - Math.min(target.length, 120) * 0.1;
}

export interface LineSearchMatch {
  line: number;
  column: number;
  start: number;
  end: number;
  preview: string;
  matchStart: number;
  matchEnd: number;
}

export function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function buildSearchRegex(
  query: string,
  options: TextSearchOptions = {},
): { regex: RegExp | null; invalid: boolean } {
  if (!query) return { regex: null, invalid: false };
  const flags = options.caseSensitive ? "g" : "gi";
  try {
    const core = options.regexp ? query : escapeRegExp(query);
    const pattern = options.wholeWord ? `\\b(?:${core})\\b` : core;
    return { regex: new RegExp(pattern, flags), invalid: false };
  } catch {
    return { regex: null, invalid: true };
  }
}

export function searchTextLines(
  text: string,
  query: string,
  maxMatches = 40,
  options: TextSearchOptions = {},
): LineSearchMatch[] {
  if (!text || !query) return [];
  const { regex } = buildSearchRegex(query, options);
  if (!regex) return [];

  const results: LineSearchMatch[] = [];
  const lineStarts: number[] = [0];
  for (let i = 0; i < text.length; i += 1) {
    if (text.charCodeAt(i) === 10) lineStarts.push(i + 1);
  }
  const lines = text.split(/\r?\n/);

  const findLineIndex = (offset: number): number => {
    let lo = 0;
    let hi = lineStarts.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (lineStarts[mid]! <= offset) lo = mid + 1;
      else hi = mid - 1;
    }
    return Math.max(0, hi);
  };

  let match = regex.exec(text);
  while (match !== null && results.length < maxMatches) {
    const matchedText = match[0] ?? "";
    const start = match.index;
    const end = start + matchedText.length;

    if (matchedText.length === 0) {
      regex.lastIndex = start + 1;
      if (regex.lastIndex > text.length) break;
      match = regex.exec(text);
      continue;
    }

    const lineIdx = findLineIndex(start);
    const lineStartOffset = lineStarts[lineIdx] ?? 0;
    const rawLine = lines[lineIdx] ?? "";
    const col0 = Math.max(0, start - lineStartOffset);
    const trimmedStart = rawLine.length - rawLine.trimStart().length;
    const previewFull = rawLine.trim();
    const relIndex = Math.max(0, col0 - trimmedStart);
    const lineMatchLen = Math.min(matchedText.length, Math.max(1, rawLine.length - col0));

    let preview = previewFull;
    let matchStart = relIndex;
    if (preview.length > 140) {
      const sliceStart = Math.max(0, relIndex - 40);
      preview = (sliceStart > 0 ? "…" : "") + preview.slice(sliceStart, sliceStart + 140);
      matchStart = relIndex - sliceStart + (sliceStart > 0 ? 1 : 0);
    }
    const matchEnd = Math.min(preview.length, matchStart + lineMatchLen);

    results.push({
      line: lineIdx + 1,
      column: col0 + 1,
      start,
      end,
      preview,
      matchStart,
      matchEnd,
    });

    match = regex.exec(text);
  }

  return results;
}

export function replaceAllText(
  text: string,
  query: string,
  replacement: string,
  options: TextSearchOptions = {},
): { text: string; count: number; invalid: boolean } {
  if (!query) return { text, count: 0, invalid: false };
  const { regex, invalid } = buildSearchRegex(query, options);
  if (invalid || !regex) return { text, count: 0, invalid };

  let count = 0;
  let out = "";
  let lastIndex = 0;
  let match = regex.exec(text);

  while (match !== null) {
    const matched = match[0] ?? "";
    const start = match.index;
    if (matched.length === 0) {
      regex.lastIndex = start + 1;
      if (regex.lastIndex > text.length) break;
      match = regex.exec(text);
      continue;
    }
    out += text.slice(lastIndex, start);
    if (options.regexp) {
      const single = new RegExp(regex.source, options.caseSensitive ? "" : "i");
      out += matched.replace(single, replacement);
    } else {
      out += replacement;
    }
    lastIndex = start + matched.length;
    count += 1;
    match = regex.exec(text);
  }

  if (count === 0) return { text, count: 0, invalid: false };
  out += text.slice(lastIndex);
  return { text: out, count, invalid: false };
}

export function replaceSingleTextMatch(
  text: string,
  start: number,
  end: number,
  query: string,
  replacement: string,
  options: TextSearchOptions = {},
): { text: string; replaced: boolean } {
  if (start < 0 || end <= start || end > text.length) {
    return { text, replaced: false };
  }
  const segment = text.slice(start, end);
  let nextSegment = replacement;
  if (options.regexp && query) {
    const { regex, invalid } = buildSearchRegex(query, options);
    if (invalid || !regex) return { text, replaced: false };
    const single = new RegExp(regex.source, options.caseSensitive ? "" : "i");
    nextSegment = segment.replace(single, replacement);
  }
  return {
    text: text.slice(0, start) + nextSegment + text.slice(end),
    replaced: true,
  };
}
