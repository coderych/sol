import MarkdownIt from "markdown-it";
import type { MarkdownIt as MarkdownInstance, RendererRule, StateCore, Token } from "markdown-it";

/** 代码高亮回调：接收代码块原文与语言标识，返回可直接插入 `<code>` 的 HTML。 */
export type CodeHighlighter = (code: string, language: string) => string;

export interface OutlineItem {
  /** 标题层级 1–6。 */
  level: number;
  /** 去掉 Markdown 标记后的纯文本。 */
  text: string;
  /** 标题所在行号，0 基。 */
  line: number;
}

// 空的待办项 `- [ ] ` 在解析后内容就是 `[ ]`，没有尾随空格，需要允许行尾。
const TASK_PREFIX = /^\[([ xX])\](?:\s+|$)/;
const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const FENCE = /^\s{0,3}(`{3,}|~{3,})/;

const TASK_BOX_EMPTY = '<span class="sol-task-box" aria-hidden="true"></span>';
const TASK_BOX_CHECKED =
  '<span class="sol-task-box is-checked" aria-hidden="true"><svg viewBox="0 0 16 16" focusable="false"><path d="M3.5 8.4l2.8 2.8 6.2-6.2" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg></span>';

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => {
    switch (char) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      default:
        return "&#39;";
    }
  });
}

/** 本地图片没有可用的读取令牌，只能渲染占位，避免出现裂图。 */
const renderImage: RendererRule = (tokens, index, options, _env, self) => {
  const token = tokens[index]!;
  const source = String(token.attrGet("src") ?? "");
  const alt = token.content || String(token.attrGet("title") ?? "");
  if (!/^(?:https?:|data:)/i.test(source)) {
    const label = alt ? `图片：${alt}` : "图片";
    // 保留原始地址与替代文本，富文本编辑回写时不会把图片变成普通文字。
    return `<span class="sol-image-missing" title="${escapeHtml(source)}" data-src="${escapeHtml(source)}" data-alt="${escapeHtml(alt)}">${escapeHtml(label)}</span>`;
  }
  token.attrSet("loading", "lazy");
  return self.renderToken(tokens, index, options);
};

const renderLinkOpen: RendererRule = (tokens, index, options, _env, self) => {
  const token = tokens[index]!;
  if (token.attrIndex("target") < 0) token.attrPush(["target", "_blank"]);
  if (token.attrIndex("rel") < 0) token.attrPush(["rel", "noreferrer noopener"]);
  return self.renderToken(tokens, index, options);
};

/** 给标题写入源码行号，侧栏大纲据此定位预览区。 */
const renderHeadingOpen: RendererRule = (tokens, index, options, _env, self) => {
  const token = tokens[index]!;
  if (token.map) token.attrSet("data-line", String(token.map[0]));
  return self.renderToken(tokens, index, options);
};

function listItemIndex(tokens: Token[], index: number): number {
  for (let step = 1; step <= 3; step += 1) {
    const token = tokens[index - step];
    if (!token) return -1;
    if (token.type === "list_item_open") return index - step;
    if (token.type === "paragraph_open") continue;
    return -1;
  }
  return -1;
}

/** 把列表项开头的 `[ ]` / `[x]` 换成复选框，其余渲染交给 markdown-it。 */
function taskListRule(state: StateCore): void {
  const tokens = state.tokens;
  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index]!;
    if (token.type !== "inline") continue;
    const match = TASK_PREFIX.exec(token.content);
    if (!match) continue;
    const itemIndex = listItemIndex(tokens, index);
    if (itemIndex < 0) continue;
    const checked = match[1]!.toLowerCase() === "x";
    token.content = token.content.slice(match[0].length);
    const first = token.children?.[0];
    if (first?.type === "text") first.content = first.content.slice(match[0].length);
    // 空的待办项没有 inline 子节点，也要补上复选框，方便回车后直接输入。
    if (!token.children) token.children = [];
    tokens[itemIndex]!.attrJoin("class", "sol-task-item");
    const box = new state.Token("html_inline", "", 0);
    box.content = checked ? TASK_BOX_CHECKED : TASK_BOX_EMPTY;
    const space = new state.Token("text", "", 0);
    space.content = " ";
    token.children.unshift(space);
    token.children.unshift(box);
  }
}

function buildRenderer(highlight?: CodeHighlighter): MarkdownInstance {
  const markdown = new MarkdownIt({
    html: false,
    linkify: true,
    breaks: false,
    typographer: false,
  });
  markdown.renderer.rules.link_open = renderLinkOpen;
  markdown.renderer.rules.heading_open = renderHeadingOpen;
  markdown.renderer.rules.image = renderImage;
  markdown.core.ruler.after("inline", "sol-task-list", taskListRule);
  if (highlight) {
    markdown.options.highlight = (code, language) => {
      const languageName = language.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
      const body = highlight(code.replace(/\n$/, ""), languageName);
      return `<pre class="sol-code" data-lang="${languageName}"><code class="sol-code-body">${body}</code></pre>`;
    };
  }
  return markdown;
}

let cachedRenderer: { highlight?: CodeHighlighter; markdown: MarkdownInstance } | null = null;

/** 渲染 Markdown；高亮回调变化时重建渲染器，未提供时输出转义后的纯代码。 */
export function renderMarkdown(source: string, highlight?: CodeHighlighter): string {
  if (!cachedRenderer || cachedRenderer.highlight !== highlight) {
    cachedRenderer = { highlight, markdown: buildRenderer(highlight) };
  }
  return cachedRenderer.markdown.render(source);
}

function plainHeadingText(raw: string): string {
  return raw
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/(\*\*|__|\*|_|~~)/g, "")
    .replace(/<[^>]+>/g, "")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&")
    .trim();
}

/** 提取 ATX 标题大纲，跳过围栏代码块里的 `#` 行。 */
export function extractOutline(source: string): OutlineItem[] {
  const items: OutlineItem[] = [];
  let fence: string | null = null;
  const lines = source.split("\n");
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!;
    const fenceMatch = FENCE.exec(line);
    if (fenceMatch) {
      const marker = fenceMatch[1]!;
      if (!fence) fence = marker[0]!;
      else if (marker[0] === fence) fence = null;
      continue;
    }
    if (fence) continue;
    const heading = HEADING.exec(line);
    if (!heading) continue;
    const text = plainHeadingText(heading[2]!);
    if (text) items.push({ level: heading[1]!.length, text, line: index });
  }
  return items;
}

export type MarkdownBlockKind =
  | "heading"
  | "paragraph"
  | "list"
  | "quote"
  | "code"
  | "table"
  | "hr"
  | "html";

/** 文档被切成可独立渲染的顶层块，供 Typora 式「点击即编辑」使用。 */
export interface MarkdownBlock {
  /** 起始行号（0 基），用于把编辑结果写回原文。 */
  start: number;
  /** 结束行号（不含）。 */
  end: number;
  /** 块的原始 Markdown 源码，保留缩进。 */
  source: string;
  /** 渲染后的 HTML。 */
  html: string;
  /** 块类型，用于编辑态选择等宽字体与间距。 */
  kind: MarkdownBlockKind;
  /** 标题层级 1–6，仅 heading 有值。 */
  level?: number;
}

const blockParser = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: false,
  typographer: false,
});

function blockKind(token: Token): MarkdownBlockKind {
  switch (token.type) {
    case "heading_open":
      return "heading";
    case "bullet_list_open":
    case "ordered_list_open":
      return "list";
    case "blockquote_open":
      return "quote";
    case "fence":
    case "code_block":
      return "code";
    case "table_open":
      return "table";
    case "hr":
      return "hr";
    case "html_block":
      return "html";
    default:
      return "paragraph";
  }
}

function startsBlock(token: Token): boolean {
  if (token.nesting === 1) return true;
  return (
    token.type === "fence" ||
    token.type === "code_block" ||
    token.type === "hr" ||
    token.type === "html_block"
  );
}

/**
 * 按 markdown-it 的顶层 token 切块。
 * 只取 level 0 的块级 token：列表、引用里的段落不会单独成块，点开编辑的仍是整个列表。
 */
export function splitBlocks(source: string, highlight?: CodeHighlighter): MarkdownBlock[] {
  if (!source.trim()) return [];
  const lines = source.split("\n");
  const blocks: MarkdownBlock[] = [];
  for (const token of blockParser.parse(source, {})) {
    if (token.level !== 0 || !token.map || !startsBlock(token)) continue;
    const [start, mappedEnd] = token.map;
    // 列表等块的 map 会带上后面的空行；裁掉尾随空行，避免改写时吞掉与下个块之间的分隔。
    let end = mappedEnd;
    while (end > start && !(lines[end - 1] ?? "").trim()) end -= 1;
    // 保留行尾空格：`# ` 这类空标题需要空格才能被识别，块范围本身已裁掉尾随空行。
    const text = lines.slice(start, end).join("\n");
    if (!text.trim()) continue;
    const level = token.type === "heading_open" ? Number(token.tag.slice(1)) || 1 : undefined;
    blocks.push({
      start,
      end,
      source: text,
      html: renderMarkdown(text, highlight),
      kind: blockKind(token),
      level,
    });
  }
  return blocks;
}

/** 用一组行替换块占用的行范围，其余行保持不变。 */
export function replaceBlockLines(
  source: string,
  block: Pick<MarkdownBlock, "start" | "end">,
  replacement: string[],
): string {
  const lines = source.split("\n");
  lines.splice(block.start, block.end - block.start, ...replacement);
  return lines.join("\n");
}

/** 用编辑后的文本替换某个块的原始行，空文本表示删除该块。 */
export function replaceBlockSource(
  source: string,
  block: Pick<MarkdownBlock, "start" | "end">,
  text: string,
): string {
  return replaceBlockLines(source, block, text.length ? text.split("\n") : []);
}

/** 与 sol.plugin.json 中 text.regexp 保持一致的 Markdown 文本识别正则（安全无回溯）。 */
export const MARKDOWN_MATCH_PATTERN =
  "(?:^[ \\t]*(?:#{1,6}[ \\t]+\\S|```|~~~|>[ \\t]+\\S|[-*+][ \\t]+\\S|\\|[^|\\n]+\\|)|!?\\[[^\\]\\n]+\\]\\([^)\\s\\n]+\\)|\\*\\*[^*\\n]+\\*\\*)";

const MARKDOWN_MATCH_REGEX = new RegExp(MARKDOWN_MATCH_PATTERN, "m");

/** 判断一段输入文本是否包含常见 Markdown 语法特征。 */
export function looksLikeMarkdown(text: string): boolean {
  if (text.trim().length < 3) return false;
  return MARKDOWN_MATCH_REGEX.test(text);
}
