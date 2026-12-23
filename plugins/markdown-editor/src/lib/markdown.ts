import MarkdownIt from "markdown-it";
import type { MarkdownIt as MarkdownInstance, RendererRule, StateCore, Token } from "markdown-it";
import { collapsedCodePreview, countCodeLines } from "./code-folding.js";
import { getCachedImageDisplayUrl, isSolImageRef } from "./image-assets.js";
import { parseImageMeta } from "./image-meta.js";
import { languageDisplayLabel } from "./languages.js";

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

const CHEVRON_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5.5 3.5L10.5 8l-5 4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const COPY_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>';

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

function isSafeLinkHref(href: string): boolean {
  const trimmed = href.trim();
  return /^(?:https?:|mailto:)/i.test(trimmed);
}

/** 渲染图片：支持 sol-img:// 本地资源异步水合、宽高、对齐、描边/阴影样式、旋转、裁剪、跳转链接与描述。 */
const renderImage: RendererRule = (tokens, index) => {
  const token = tokens[index]!;
  const source = String(token.attrGet("src") ?? "");
  const rawTitle = String(token.attrGet("title") ?? "");
  const meta = parseImageMeta(rawTitle);
  const alt = token.content || meta.title || "";
  const align = meta.align ?? "left";
  const styleKind = meta.style ?? "none";

  const isSolImg = isSolImageRef(source);
  const isRenderable = isSolImg || /^(?:https?:|data:image\/)/i.test(source);
  if (!isRenderable) {
    const label = alt ? `图片：${alt}` : "图片";
    return `<span class="sol-image-missing" title="${escapeHtml(source)}" data-src="${escapeHtml(source)}" data-alt="${escapeHtml(alt)}">${escapeHtml(label)}</span>`;
  }

  const displayUrl = isSolImg ? (getCachedImageDisplayUrl(source) ?? "") : source;
  const frameStyles: string[] = [];
  if (meta.width) frameStyles.push(`width:${meta.width}px`);
  if (meta.height) frameStyles.push(`height:${meta.height}px`);
  const frameStyleAttr = frameStyles.length ? ` style="${frameStyles.join(";")}"` : "";

  const imgStyles: string[] = [];
  if (meta.rotate) imgStyles.push(`transform:rotate(${meta.rotate}deg)`);
  if (meta.crop) {
    const top = (meta.crop.y * 100).toFixed(2);
    const right = ((1 - meta.crop.x - meta.crop.w) * 100).toFixed(2);
    const bottom = ((1 - meta.crop.y - meta.crop.h) * 100).toFixed(2);
    const left = (meta.crop.x * 100).toFixed(2);
    imgStyles.push(`clip-path:inset(${top}% ${right}% ${bottom}% ${left}%)`);
  }
  const imgStyleAttr = imgStyles.length ? ` style="${imgStyles.join(";")}"` : "";
  const solAttr = isSolImg ? ` data-sol-img="${escapeHtml(source)}"` : "";
  const srcAttr = displayUrl ? ` src="${escapeHtml(displayUrl)}"` : "";
  const titleAttr = meta.title ? ` title="${escapeHtml(meta.title)}"` : "";

  let media = `<img${srcAttr}${solAttr} alt="${escapeHtml(alt)}"${titleAttr} loading="lazy" class="sol-img-el"${imgStyleAttr} />`;
  if (meta.link && isSafeLinkHref(meta.link)) {
    media = `<a href="${escapeHtml(meta.link)}" target="_blank" rel="noreferrer noopener" class="sol-img-link">${media}</a>`;
  }

  const captionHtml =
    meta.showCaption && alt ? `<span class="sol-img-caption">${escapeHtml(alt)}</span>` : "";

  return (
    `<span class="sol-img-figure" data-align="${align}" data-style="${styleKind}">` +
    `<span class="sol-img-frame"${frameStyleAttr}>${media}</span>` +
    captionHtml +
    `</span>`
  );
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

/** 围栏代码块统一渲染为可折叠卡片（带折叠按钮、语言标签、行数、首行预览与复制按钮）。 */
function buildFenceRule(highlight?: CodeHighlighter): RendererRule {
  return (tokens, index) => {
    const token = tokens[index]!;
    const rawLang = token.info.trim().split(/\s+/)[0] ?? "";
    const langLower = rawLang.toLowerCase();
    const rawCode = token.content.replace(/\n$/, "");
    const lines = countCodeLines(rawCode);
    const preview = collapsedCodePreview(rawCode);
    const label = languageDisplayLabel(rawLang);
    const body = highlight ? highlight(rawCode, langLower) : escapeHtml(rawCode);
    const lineNumbers = Array.from({ length: lines }, (_, i) => String(i + 1)).join("\n");

    return (
      `<div class="sol-code-block is-reading" data-collapsed="false">` +
      `<div class="sol-code-header">` +
      `<button type="button" class="sol-code-fold-btn" data-code-fold aria-expanded="true" aria-label="折叠代码块" title="折叠代码块">${CHEVRON_SVG}</button>` +
      `<span class="sol-code-lang-badge">${escapeHtml(label)}</span>` +
      `<span class="sol-code-meta">${lines} 行</span>` +
      `<span class="sol-code-preview">${escapeHtml(preview)}</span>` +
      `<button type="button" class="sol-code-copy-btn" data-code-copy aria-label="复制代码" title="复制代码"><span class="sol-code-copy-icon">${COPY_SVG}</span><span>复制</span></button>` +
      `</div>` +
      `<div class="sol-code-body-wrap">` +
      `<div class="sol-code-gutter" aria-hidden="true">${lineNumbers}</div>` +
      `<pre class="sol-code" data-lang="${escapeHtml(langLower)}"><code class="sol-code-body">${body}</code></pre>` +
      `</div>` +
      `</div>\n`
    );
  };
}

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
  markdown.renderer.rules.fence = buildFenceRule(highlight);
  markdown.core.ruler.after("inline", "sol-task-list", taskListRule);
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
    if (line.length > 4096 && !line.trimStart().startsWith("#")) continue;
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

/** 与 sol.plugin.json 中 text.regexp 保持一致的 Markdown 文本识别正则（安全无回溯）。 */
export const MARKDOWN_MATCH_PATTERN =
  "(?:^[ \\t]*(?:#{1,6}[ \\t]+\\S|```|~~~|>[ \\t]+\\S|[-*+][ \\t]+\\S|\\|[^|\\n]+\\|)|!?\\[[^\\]\\n]+\\]\\([^)\\s\\n]+\\)|\\*\\*[^*\\n]+\\*\\*)";

const MARKDOWN_MATCH_REGEX = new RegExp(MARKDOWN_MATCH_PATTERN, "m");

/** 判断一段输入文本是否包含常见 Markdown 语法特征。 */
export function looksLikeMarkdown(text: string): boolean {
  if (text.trim().length < 3) return false;
  return MARKDOWN_MATCH_REGEX.test(text);
}
