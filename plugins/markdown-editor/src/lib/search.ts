export interface SearchOptions {
  caseSensitive?: boolean;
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

/**
 * 在文本中查找所有非重叠匹配（普通子串匹配，支持大小写开关）。
 */
export function findTextMatches(
  content: string,
  query: string,
  options: SearchOptions = {},
): TextMatch[] {
  if (!query || !content) return [];
  const caseSensitive = Boolean(options.caseSensitive);
  const haystack = caseSensitive ? content : content.toLowerCase();
  const needle = caseSensitive ? query : query.toLowerCase();
  const maxMatches = options.maxMatches ?? Number.POSITIVE_INFINITY;

  const matches: TextMatch[] = [];
  let line = 0;
  let lineStart = 0;
  let cursor = 0;

  while (cursor <= haystack.length - needle.length && matches.length < maxMatches) {
    const found = haystack.indexOf(needle, cursor);
    if (found < 0) break;

    // 推进到 found 所在的行与行首偏移
    for (let i = cursor; i < found; i++) {
      if (content.charCodeAt(i) === 10) {
        line++;
        lineStart = i + 1;
      }
    }

    matches.push({
      start: found,
      end: found + needle.length,
      line,
      column: found - lineStart,
      index: matches.length,
    });

    // 推进 cursor 并同步统计跨越的换行（支持多行 query）
    const nextCursor = found + needle.length;
    for (let i = found; i < nextCursor; i++) {
      if (content.charCodeAt(i) === 10) {
        line++;
        lineStart = i + 1;
      }
    }
    cursor = nextCursor;
  }

  return matches;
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
