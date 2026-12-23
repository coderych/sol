import type { Mark, Node as ProseNode } from "@milkdown/kit/prose/model";

export interface MarkDelimiters {
  open: string;
  close: string;
}

export interface ActiveMarkSpan {
  mark: Mark;
  from: number;
  to: number;
  open: string;
  close: string;
}

export interface ActiveMarkContext {
  spans: ActiveMarkSpan[];
  outerFrom: number;
  outerTo: number;
}

/** 行内 Mark 对应的 Markdown 语法界定符。 */
export function markDelimiters(mark: Mark): MarkDelimiters | null {
  switch (mark.type.name) {
    case "strong":
      return { open: "**", close: "**" };
    case "emphasis":
      return { open: "*", close: "*" };
    case "strike_through":
      return { open: "~~", close: "~~" };
    case "inlineCode":
      return { open: "`", close: "`" };
    case "link": {
      const href = String(mark.attrs.href ?? "");
      const title = String(mark.attrs.title ?? "");
      const close = title ? `](${href} "${title}")` : `](${href})`;
      return { open: "[", close };
    }
    default:
      return null;
  }
}

interface TextSegment {
  from: number;
  to: number;
  marks: readonly Mark[];
}

function collectTextSegments(parent: ProseNode, parentStart: number): TextSegment[] {
  const segments: TextSegment[] = [];
  let offset = 0;
  parent.forEach((child) => {
    const from = parentStart + offset;
    const to = from + child.nodeSize;
    if (child.isText) {
      segments.push({ from, to, marks: child.marks });
    }
    offset += child.nodeSize;
  });
  return segments;
}

/**
 * 计算光标处激活的行内格式范围（光标进入或紧贴行内格式时展开两侧语法标记）。
 * 返回按范围从外到内排序的标记区间，以及最外层合并区间。
 */
export function findActiveMarkContext(
  parent: ProseNode,
  cursorPos: number,
  parentStart: number,
): ActiveMarkContext | null {
  if (!parent.isTextblock || parent.type.name === "code_block") return null;
  const segments = collectTextSegments(parent, parentStart);
  if (!segments.length) return null;

  let anchorIndex = -1;
  for (let i = 0; i < segments.length; i += 1) {
    const seg = segments[i]!;
    if (cursorPos > seg.from && cursorPos < seg.to) {
      anchorIndex = i;
      break;
    }
  }
  if (anchorIndex < 0) {
    const leftIndex = segments.findIndex((seg) => seg.to === cursorPos && seg.marks.length > 0);
    if (leftIndex >= 0) {
      anchorIndex = leftIndex;
    } else {
      const rightIndex = segments.findIndex(
        (seg) => seg.from === cursorPos && seg.marks.length > 0,
      );
      if (rightIndex >= 0) anchorIndex = rightIndex;
    }
  }
  if (anchorIndex < 0) return null;

  const anchor = segments[anchorIndex]!;
  const supported = anchor.marks.filter((mark) => markDelimiters(mark) !== null);
  if (!supported.length) return null;

  const spans: ActiveMarkSpan[] = [];
  for (const mark of supported) {
    const delimiters = markDelimiters(mark);
    if (!delimiters) continue;
    let startIdx = anchorIndex;
    while (startIdx > 0) {
      const prev = segments[startIdx - 1]!;
      const curr = segments[startIdx]!;
      if (prev.to !== curr.from || !prev.marks.some((m) => m.eq(mark))) break;
      startIdx -= 1;
    }
    let endIdx = anchorIndex;
    while (endIdx + 1 < segments.length) {
      const curr = segments[endIdx]!;
      const next = segments[endIdx + 1]!;
      if (curr.to !== next.from || !next.marks.some((m) => m.eq(mark))) break;
      endIdx += 1;
    }
    spans.push({
      mark,
      from: segments[startIdx]!.from,
      to: segments[endIdx]!.to,
      open: delimiters.open,
      close: delimiters.close,
    });
  }
  if (!spans.length) return null;

  const priority: Record<string, number> = {
    link: 0,
    strong: 1,
    emphasis: 2,
    strike_through: 3,
    inlineCode: 4,
  };
  spans.sort((a, b) => {
    const widthDiff = b.to - b.from - (a.to - a.from);
    if (widthDiff !== 0) return widthDiff;
    return (priority[a.mark.type.name] ?? 9) - (priority[b.mark.type.name] ?? 9);
  });

  let outerFrom = spans[0]!.from;
  let outerTo = spans[0]!.to;
  for (const span of spans) {
    if (span.from < outerFrom) outerFrom = span.from;
    if (span.to > outerTo) outerTo = span.to;
  }

  return { spans, outerFrom, outerTo };
}

/**
 * 解析类似 `| 列1 | 列2 |` 的表头快捷输入行。
 * 至少需要 2 列，且不含转义管道符破坏结构。
 */
export function parseQuickTableHeader(line: string): string[] | null {
  const trimmed = line.trim();
  if (!trimmed.startsWith("|") || !trimmed.endsWith("|") || trimmed.length < 3) return null;
  const inner = trimmed.slice(1, -1);
  if (!inner.includes("|")) return null;
  const cells = inner.split("|").map((cell) => cell.trim());
  if (cells.length < 2 || cells.length > 12) return null;
  if (cells.every((cell) => /^:?-{2,}:?$/.test(cell))) return null;
  return cells;
}

/** 解析围栏代码块首行（如 ```` ```ts ```` 或 `~~~python3`）。 */
export function parseCodeFenceLine(line: string): { language: string } | null {
  const match = /^\s{0,3}(?:`{3,}|~{3,})([^\s`~]*)\s*$/.exec(line);
  if (!match) return null;
  return { language: (match[1] ?? "").trim() };
}

/** 判断一整行是否为分隔线语法（`---` / `***` / `___`）。 */
export function isHorizontalRuleLine(line: string): boolean {
  return /^\s{0,3}(?:-\s*-\s*-+[-\s]*|\*\s*\*\s*\*+[*\s]*|_\s*_\s*_+[_\s]*)$/.test(line);
}

export interface SlashTriggerMatch {
  /** `/` 符号在文档中的起始位置。 */
  from: number;
  /** 光标在文档中的结束位置。 */
  to: number;
  /** `/` 之后的过滤查询词。 */
  query: string;
  /** 若当前视觉行前存在 hardbreak，记录该 hardbreak 位置以便插入块前先拆分段落。 */
  hardbreakBeforePos: number | null;
}

/**
 * 提取光标所在视觉行行首的 `/` 快速插入触发区间：
 * - 兼容空行、已有文本行首（`/|正文`）、`Shift+Enter` 硬换行后的新行，以及零宽占位符（`\u200B`）；
 * - 跳过代码块内部与含空格的普通路径输入。
 */
export function extractSlashTrigger(
  parent: ProseNode,
  cursorPos: number,
  parentStart: number,
): SlashTriggerMatch | null {
  if (parent.type.name !== "paragraph" && parent.type.name !== "heading") return null;
  const cursorOffset = cursorPos - parentStart;
  if (cursorOffset <= 0 || cursorOffset > parent.content.size) return null;

  let lineStartOffset = 0;
  let hardbreakBeforePos: number | null = null;
  let lineText = "";
  let offset = 0;

  parent.forEach((child) => {
    const childStart = offset;
    const childEnd = offset + child.nodeSize;
    offset = childEnd;
    if (childStart >= cursorOffset) return;

    if (child.type.name === "hardbreak") {
      lineStartOffset = childEnd;
      hardbreakBeforePos = parentStart + childStart;
      lineText = "";
      return;
    }

    if (child.isText && child.text) {
      const sliceEnd = Math.min(child.text.length, cursorOffset - childStart);
      const piece = child.text.slice(0, sliceEnd);
      const nlIndex = piece.lastIndexOf("\n");
      if (nlIndex >= 0) {
        lineStartOffset = childStart + nlIndex + 1;
        hardbreakBeforePos = null;
        lineText = piece.slice(nlIndex + 1);
      } else {
        lineText += piece;
      }
      return;
    }

    // 遇到图片等其他行内非文本节点时重置行首起点，避免跨节点误触
    lineStartOffset = childEnd;
    hardbreakBeforePos = null;
    lineText = "";
  });

  const match = /^[\u200B\uFEFF \t]*\/([^\s/]{0,20})$/.exec(lineText);
  if (!match) return null;

  const slashOffsetInLine = lineText.indexOf("/");
  if (slashOffsetInLine < 0) return null;

  const from = parentStart + lineStartOffset + slashOffsetInLine;
  const to = cursorPos;
  if (from >= to) return null;

  return {
    from,
    to,
    query: match[1] ?? "",
    hardbreakBeforePos,
  };
}

export { tokenizeCodeBlock, highlightCodeBlock } from "./languages.js";
export type { CodeToken } from "@sol/ui";
