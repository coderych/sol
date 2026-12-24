export interface ParsedQuickOpen {
  mode: "files" | "commands" | "goto";
  query: string;
  line: number | null;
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
  preview: string;
  matchStart: number;
  matchEnd: number;
}

export function searchTextLines(text: string, query: string, maxMatches = 40): LineSearchMatch[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [];
  const results: LineSearchMatch[] = [];
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const rawLine = lines[i]!;
    const lower = rawLine.toLowerCase();
    const index = lower.indexOf(needle);
    if (index < 0) continue;
    const trimmedStart = rawLine.length - rawLine.trimStart().length;
    const previewFull = rawLine.trim();
    const relIndex = Math.max(0, index - trimmedStart);
    let preview = previewFull;
    let matchStart = relIndex;
    if (preview.length > 140) {
      const start = Math.max(0, relIndex - 40);
      preview = (start > 0 ? "…" : "") + preview.slice(start, start + 140);
      matchStart = relIndex - start + (start > 0 ? 1 : 0);
    }
    const matchEnd = Math.min(preview.length, matchStart + needle.length);
    results.push({
      line: i + 1,
      column: index + 1,
      preview,
      matchStart,
      matchEnd,
    });
    if (results.length >= maxMatches) break;
  }
  return results;
}
