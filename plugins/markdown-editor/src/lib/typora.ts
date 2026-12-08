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
 * 计算光标处激活的行内格式范围（对标 Typora：光标进入或紧贴行内格式时展开两侧语法标记）。
 * 返回按范围从外到内排序的标记区间，以及最外层合并区间（供就地编辑行内源码）。
 */
export function findActiveMarkContext(
  parent: ProseNode,
  cursorPos: number,
  parentStart: number,
): ActiveMarkContext | null {
  if (!parent.isTextblock || parent.type.name === "code_block") return null;
  const segments = collectTextSegments(parent, parentStart);
  if (!segments.length) return null;

  // 优先取光标严格落在内部的分段；落在边界时优先左侧带标记分段，其次右侧带标记分段。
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

  // 范围更宽的标记排在外层；范围一致时 link 最外、strong > emphasis > strike_through > inlineCode。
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

/* ---------- 轻量代码块词法高亮（与 @sol/ui highlightLine 配色一致） ---------- */

export interface CodeToken {
  from: number;
  to: number;
  className: string;
}

const LANGUAGE_FAMILY: Record<string, "js" | "css" | "html" | "shell" | "markdown"> = {
  js: "js",
  javascript: "js",
  jsx: "js",
  mjs: "js",
  cjs: "js",
  ts: "js",
  typescript: "js",
  tsx: "js",
  json: "js",
  jsonc: "js",
  rs: "js",
  rust: "js",
  py: "js",
  python: "js",
  go: "js",
  java: "js",
  c: "js",
  h: "js",
  cpp: "js",
  vue: "html",
  svelte: "html",
  html: "html",
  xml: "html",
  svg: "html",
  css: "css",
  scss: "css",
  less: "css",
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  shell: "shell",
  yml: "shell",
  yaml: "shell",
  toml: "shell",
  md: "markdown",
  markdown: "markdown",
};

const JS_KEYWORDS =
  "await|async|break|case|catch|class|const|continue|default|delete|do|else|enum|export|extends|finally|for|from|function|if|implements|import|in|instanceof|interface|let|new|of|return|satisfies|static|super|switch|throw|try|type|typeof|var|void|while|yield|as|declare|namespace|readonly|private|public|protected|abstract|keyof|infer|def|fn|pub|mut|impl|struct|trait|match|use|mod|crate|self|None|True|False";
const JS_LITERALS = "true|false|null|undefined|NaN|Infinity|this";

type Rule = [source: string, className: string, flags?: string];

const RULE_SETS: Record<string, Rule[]> = {
  js: [
    ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
    ["\\/\\/[^\\n]*", "c-comment"],
    ["`(?:\\\\.|[^`\\\\])*`", "c-string"],
    ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
    ["'(?:\\\\.|[^'\\\\])*'", "c-string"],
    ["\\b(?:0x[\\da-f]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?)\\b", "c-number", "i"],
    [`\\b(?:${JS_LITERALS})\\b`, "c-literal"],
    [`\\b(?:${JS_KEYWORDS})\\b`, "c-keyword"],
    ["\\b[A-Za-z_$][\\w$]*(?=\\s*\\()", "c-func"],
    ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
  ],
  css: [
    ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
    ["\"[^\"]*\"|'[^']*'", "c-string"],
    [
      "(?:#[0-9a-f]{3,8}|\\b\\d+(?:\\.\\d+)?(?:px|rem|em|%|s|ms|deg|vh|vw|fr)?)\\b",
      "c-number",
      "i",
    ],
    ["--[\\w-]+", "c-attr"],
    ["[-a-z]+(?=\\s*:)", "c-keyword", "i"],
    ["@[\\w-]+", "c-literal"],
    ["[{}();:,]", "c-op"],
  ],
  html: [
    ["<!--[\\s\\S]*?-->", "c-comment"],
    ["<\\/?[\\w:-]+", "c-tag"],
    ["[\\w:-]+(?=\\s*=)", "c-attr"],
    ["\"[^\"]*\"|'[^']*'", "c-string"],
    [">", "c-tag"],
  ],
  shell: [
    ["#[^\\n]*", "c-comment"],
    ["\"[^\"]*\"|'[^']*'", "c-string"],
    ["^\\s*[\\w.-]+(?=:)", "c-keyword"],
    ["\\b\\d+(?:\\.\\d+)?\\b", "c-number"],
  ],
  markdown: [
    ["^#{1,6} [^\\n]*", "c-keyword"],
    ["`[^`]*`", "c-string"],
    ["\\*\\*[^*]+\\*\\*", "c-literal"],
    ["^[-*+] ", "c-op"],
    ["\\[[^\\]]*\\]\\([^)]*\\)", "c-func"],
  ],
};

const STICKY: Record<string, [RegExp, string][]> = Object.fromEntries(
  Object.entries(RULE_SETS).map(([family, rules]) => [
    family,
    rules.map(([source, className, flags = ""]) => [new RegExp(source, `${flags}y`), className]),
  ]),
);

/** 返回代码块整段文本的高亮偏移区间（用于 ProseMirror Decoration.inline）。 */
export function tokenizeCodeBlock(code: string, language = ""): CodeToken[] {
  const family = LANGUAGE_FAMILY[language.trim().toLowerCase()];
  if (!family || !code) return [];
  const rules = STICKY[family];
  if (!rules) return [];
  const tokens: CodeToken[] = [];
  const lines = code.split("\n");
  let baseOffset = 0;
  for (const line of lines) {
    let index = 0;
    while (index < line.length) {
      let bestLength = 0;
      let bestClass = "";
      for (const [pattern, className] of rules) {
        pattern.lastIndex = index;
        const match = pattern.exec(line);
        if (match && match[0].length > bestLength) {
          bestLength = match[0].length;
          bestClass = className;
        }
      }
      if (bestLength > 0) {
        tokens.push({
          from: baseOffset + index,
          to: baseOffset + index + bestLength,
          className: bestClass,
        });
        index += bestLength;
        continue;
      }
      index += 1;
    }
    baseOffset += line.length + 1;
  }
  return tokens;
}
