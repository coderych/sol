/**
 * 代码块编辑与折叠辅助函数（纯函数，便于单测）。
 */

export const CODE_INDENT = "  ";

/** 计算代码块内按下 Enter 时的自动缩进（继承当前行前导空白，遇到开括号或冒号追加一级缩进）。 */
export function computeAutoIndent(textBeforeCursor: string): string {
  const lineStart = textBeforeCursor.lastIndexOf("\n") + 1;
  const currentLine = textBeforeCursor.slice(lineStart);
  const leadingMatch = /^[ \t]*/.exec(currentLine);
  const baseIndent = leadingMatch?.[0] ?? "";
  const trimmed = currentLine.trimEnd();
  if (trimmed.length > 0 && /[{[(:]$/.test(trimmed)) {
    return `${baseIndent}${CODE_INDENT}`;
  }
  return baseIndent;
}

export interface IndentResult {
  text: string;
  from: number;
  to: number;
}

/**
 * 代码块内 Tab / Shift+Tab 缩进与反缩进：
 * - 无选区 Tab：光标处插入两空格；
 * - 无选区 Shift+Tab 或跨行/带选区 Tab/Shift+Tab：逐行增删最多两空格（或一个制表符）并保持选区同步。
 */
export function indentCodeSelection(
  text: string,
  selFrom: number,
  selTo: number,
  unindent: boolean,
): IndentResult {
  const from = Math.max(0, Math.min(selFrom, text.length));
  const to = Math.max(from, Math.min(selTo, text.length));

  if (!unindent && from === to) {
    return {
      text: `${text.slice(0, from)}${CODE_INDENT}${text.slice(to)}`,
      from: from + CODE_INDENT.length,
      to: to + CODE_INDENT.length,
    };
  }

  const blockStart = text.lastIndexOf("\n", Math.max(0, from - 1)) + 1;
  const effectiveTo = to > from && text[to - 1] === "\n" ? to - 1 : to;
  const nextNewline = text.indexOf("\n", effectiveTo);
  const blockEnd = nextNewline < 0 ? text.length : nextNewline;

  const targetSlice = text.slice(blockStart, blockEnd);
  const lines = targetSlice.split("\n");
  let nextFrom = from;
  let nextTo = to;
  let offset = blockStart;

  const updated = lines.map((line, index) => {
    const lineLen = line.length;
    if (!unindent) {
      if (index === 0) nextFrom += CODE_INDENT.length;
      nextTo += CODE_INDENT.length;
      offset += lineLen + 1;
      return `${CODE_INDENT}${line}`;
    }

    let removed = 0;
    if (line.startsWith("\t")) {
      removed = 1;
    } else if (line.startsWith(CODE_INDENT)) {
      removed = CODE_INDENT.length;
    } else if (line.startsWith(" ")) {
      removed = 1;
    }

    if (removed > 0) {
      if (index === 0) {
        const colInFirst = from - offset;
        nextFrom -= Math.min(removed, Math.max(0, colInFirst));
      }
      if (to > offset) {
        nextTo -= Math.min(removed, Math.max(0, to - offset));
      }
    }
    offset += lineLen + 1;
    return removed > 0 ? line.slice(removed) : line;
  });

  const nextText = `${text.slice(0, blockStart)}${updated.join("\n")}${text.slice(blockEnd)}`;
  return {
    text: nextText,
    from: Math.max(blockStart, nextFrom),
    to: Math.max(blockStart, Math.max(nextFrom, nextTo)),
  };
}

/** 统计代码行数（空代码块算 1 行）。 */
export function countCodeLines(code: string): number {
  if (!code) return 1;
  let lines = 1;
  for (let i = 0; i < code.length; i += 1) {
    if (code.charCodeAt(i) === 10) lines += 1;
  }
  return lines;
}

/** 折叠状态下展示的首行摘要预览（跳过前导空行，超长截断）。 */
export function collapsedCodePreview(code: string, maxLength = 72): string {
  const firstNonEmpty = code
    .split("\n")
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  if (!firstNonEmpty) return "空代码块";
  if (firstNonEmpty.length <= maxLength) return firstNonEmpty;
  return `${firstNonEmpty.slice(0, maxLength - 1)}…`;
}

/** 代码块内成对符号映射。 */
export const CODE_AUTO_PAIRS: Readonly<Record<string, string>> = {
  "(": ")",
  "[": "]",
  "{": "}",
  '"': '"',
  "'": "'",
  "`": "`",
};

/** 检测文档末尾是否已有两行连续空行（支持经典三次回车退出代码块）。 */
export function hasDoubleTrailingBlankLines(code: string, cursorOffset: number): boolean {
  if (cursorOffset !== code.length) return false;
  return code.endsWith("\n\n") && code.length >= 2;
}
