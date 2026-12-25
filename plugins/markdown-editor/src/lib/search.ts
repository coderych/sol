export interface SearchOptions {
  caseSensitive?: boolean;
  wholeWord?: boolean;
  regexp?: boolean;
  /** 单个文件内最多返回多少条行匹配，默认 100。 */
  maxMatches?: number;
}

export interface TextMatch {
  /** 在整篇文本中的起始字符偏移（0-based）。 */
  start: number;
  /** 在整篇文本中的结束字符偏移（exclusive）。 */
  end: number;
  /** 匹配所在行号（0-based）。 */
  line: number;
  /** 匹配在行内的起始列（0-based）。 */
  column: number;
  /** 匹配在全文所有命中中的序号（0-based）。 */
  index: number;
}

export interface SnippetParts {
  before: string;
  match: string;
  after: string;
}

export interface LineMatch {
  /** 0-based 行号。 */
  line: number;
  /** 0-based 列号。 */
  column: number;
  /** 在全文中的起始偏移。 */
  start: number;
  /** 在全文中的结束偏移。 */
  end: number;
  /** 该匹配是全文中的第几个命中（0-based），用于跳转后高亮对应项。 */
  matchIndex: number;
  snippet: SnippetParts;
}

export interface TextSegment {
  text: string;
  matched: boolean;
}

export function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function buildSearchRegex(
  query: string,
  options: SearchOptions = {},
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

/**
 * 在文本中查找所有非重叠匹配（支持大小写、全词与正则开关）。
 */
export function findTextMatches(
  content: string,
  query: string,
  options: SearchOptions = {},
): TextMatch[] {
  if (!query || !content) return [];
  const maxMatches = options.maxMatches ?? Number.POSITIVE_INFINITY;
  const { regex } = buildSearchRegex(query, options);
  if (!regex) return [];

  const matches: TextMatch[] = [];
  let line = 0;
  let lineStart = 0;
  let cursor = 0;

  let hit = regex.exec(content);
  while (hit !== null && matches.length < maxMatches) {
    const matchedText = hit[0] ?? "";
    const found = hit.index;
    if (matchedText.length === 0) {
      regex.lastIndex = found + 1;
      if (regex.lastIndex > content.length) break;
      hit = regex.exec(content);
      continue;
    }

    // 推进到 found 所在的行与行首偏移
    for (let i = cursor; i < found; i++) {
      if (content.charCodeAt(i) === 10) {
        line++;
        lineStart = i + 1;
      }
    }

    matches.push({
      start: found,
      end: found + matchedText.length,
      line,
      column: found - lineStart,
      index: matches.length,
    });

    // 推进 cursor 并同步统计跨越的换行（支持多行匹配）
    const nextCursor = found + matchedText.length;
    for (let i = found; i < nextCursor; i++) {
      if (content.charCodeAt(i) === 10) {
        line++;
        lineStart = i + 1;
      }
    }
    cursor = nextCursor;
    hit = regex.exec(content);
  }

  return matches;
}

/**
 * 在文本中执行全文替换（支持大小写、全词与正则捕获组替换）。
 */
export function replaceAllText(
  content: string,
  query: string,
  replacement: string,
  options: SearchOptions = {},
): { text: string; count: number; invalid: boolean } {
  if (!query) return { text: content, count: 0, invalid: false };
  const { regex, invalid } = buildSearchRegex(query, options);
  if (invalid || !regex) return { text: content, count: 0, invalid };

  let count = 0;
  let out = "";
  let lastIndex = 0;
  let hit = regex.exec(content);

  while (hit !== null) {
    const matched = hit[0] ?? "";
    const start = hit.index;
    if (matched.length === 0) {
      regex.lastIndex = start + 1;
      if (regex.lastIndex > content.length) break;
      hit = regex.exec(content);
      continue;
    }
    out += content.slice(lastIndex, start);
    if (options.regexp) {
      const single = new RegExp(regex.source, options.caseSensitive ? "" : "i");
      out += matched.replace(single, replacement);
    } else {
      out += replacement;
    }
    lastIndex = start + matched.length;
    count += 1;
    hit = regex.exec(content);
  }

  if (count === 0) return { text: content, count: 0, invalid: false };
  out += content.slice(lastIndex);
  return { text: out, count, invalid: false };
}

/**
 * 替换指定字符区间的单处匹配。
 */
export function replaceSingleTextMatch(
  content: string,
  start: number,
  end: number,
  query: string,
  replacement: string,
  options: SearchOptions = {},
): { text: string; replaced: boolean } {
  if (start < 0 || end <= start || end > content.length) {
    return { text: content, replaced: false };
  }
  const segment = content.slice(start, end);
  let nextSegment = replacement;
  if (options.regexp && query) {
    const { regex, invalid } = buildSearchRegex(query, options);
    if (invalid || !regex) return { text: content, replaced: false };
    const single = new RegExp(regex.source, options.caseSensitive ? "" : "i");
    nextSegment = segment.replace(single, replacement);
  }
  return {
    text: content.slice(0, start) + nextSegment + content.slice(end),
    replaced: true,
  };
}

/**
 * 裁剪单行内容为以匹配片段为中心的紧凑摘要。
 */
export function buildSnippet(
  lineText: string,
  column: number,
  matchLength: number,
  maxLength = 72,
): SnippetParts {
  const safeCol = Math.max(0, Math.min(column, lineText.length));
  const safeEnd = Math.max(safeCol, Math.min(safeCol + matchLength, lineText.length));
  const match = lineText.slice(safeCol, safeEnd);

  const trimmedLeft = lineText.length - lineText.trimStart().length;
  const effectiveStart = Math.min(trimmedLeft, safeCol);
  const rawBefore = lineText.slice(effectiveStart, safeCol);
  const rawAfter = lineText.slice(safeEnd).trimEnd();

  const budget = Math.max(12, maxLength - match.length);
  const beforeBudget = Math.min(rawBefore.length, Math.floor(budget * 0.4));
  const afterBudget = Math.max(0, budget - beforeBudget);

  const before =
    rawBefore.length > beforeBudget
      ? `…${rawBefore.slice(rawBefore.length - beforeBudget)}`
      : rawBefore;
  const after = rawAfter.length > afterBudget ? `${rawAfter.slice(0, afterBudget)}…` : rawAfter;

  return { before, match, after };
}

/**
 * 为全局搜索提取单篇文档的行匹配摘要列表。
 */
export function searchDocumentLines(
  content: string,
  query: string,
  options: SearchOptions = {},
): LineMatch[] {
  if (!query || !content) return [];
  const maxMatches = options.maxMatches ?? 50;
  const matches = findTextMatches(content, query, {
    caseSensitive: options.caseSensitive,
    wholeWord: options.wholeWord,
    regexp: options.regexp,
    maxMatches,
  });
  if (!matches.length) return [];

  const lines = content.split(/\r?\n/);
  const results: LineMatch[] = [];
  for (const match of matches) {
    const lineText = lines[match.line] ?? "";
    const lengthInLine = Math.min(
      match.end - match.start,
      Math.max(0, lineText.length - match.column),
    );
    results.push({
      line: match.line,
      column: match.column,
      start: match.start,
      end: match.end,
      matchIndex: match.index,
      snippet: buildSnippet(lineText, match.column, lengthInLine),
    });
  }
  return results;
}

/**
 * 检查文件名或相对路径是否命中关键词。
 */
export function matchesFileName(
  name: string,
  relativePath: string,
  query: string,
  caseSensitive = false,
): boolean {
  if (!query) return false;
  const needle = caseSensitive ? query : query.toLowerCase();
  const targetName = caseSensitive ? name : name.toLowerCase();
  const targetPath = caseSensitive ? relativePath : relativePath.toLowerCase();
  return targetName.includes(needle) || targetPath.includes(needle);
}

/**
 * 把标题/文件名拆分成高亮与非高亮片段，用于结果列表渲染。
 */
export function splitHighlightSegments(
  text: string,
  query: string,
  caseSensitive = false,
): TextSegment[] {
  if (!query || !text) return [{ text, matched: false }];
  const haystack = caseSensitive ? text : text.toLowerCase();
  const needle = caseSensitive ? query : query.toLowerCase();
  const segments: TextSegment[] = [];
  let cursor = 0;

  while (cursor < text.length) {
    const found = haystack.indexOf(needle, cursor);
    if (found < 0) {
      segments.push({ text: text.slice(cursor), matched: false });
      break;
    }
    if (found > cursor) {
      segments.push({ text: text.slice(cursor, found), matched: false });
    }
    segments.push({ text: text.slice(found, found + needle.length), matched: true });
    cursor = found + needle.length;
  }

  return segments.length ? segments : [{ text, matched: false }];
}

/** 扫描文件夹工作区时默认跳过的目录（避免扫描庞大依赖或版本库目录）。 */
const IGNORED_SEARCH_DIRS = new Set([
  ".git",
  ".svn",
  ".hg",
  "node_modules",
  "dist",
  "build",
  "target",
  ".next",
  ".nuxt",
  ".turbo",
  ".cache",
]);

export function shouldSkipSearchDirectory(name: string): boolean {
  return IGNORED_SEARCH_DIRS.has(name);
}
