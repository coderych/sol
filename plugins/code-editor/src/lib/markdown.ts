import MarkdownIt from "markdown-it";
import type { RendererRule, StateCore, Token } from "markdown-it";
import { highlightLine } from "@sol/ui";
import { languageLabel } from "./languages.js";

const TASK_PREFIX = /^\[([ xX])\](?:\s+|$)/;

const TASK_BOX_EMPTY = '<span class="sol-task-box" aria-hidden="true"></span>';
const TASK_BOX_CHECKED =
  '<span class="sol-task-box is-checked" aria-hidden="true"><svg viewBox="0 0 16 16" focusable="false"><path d="M3.5 8.4l2.8 2.8 6.2-6.2" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg></span>';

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

function highlightBlock(code: string, lang: string): string {
  return code
    .split("\n")
    .map((line) => highlightLine(line, lang))
    .join("\n");
}

const renderLinkOpen: RendererRule = (tokens, index, options, _env, self) => {
  const token = tokens[index]!;
  if (token.attrIndex("target") < 0) token.attrPush(["target", "_blank"]);
  if (token.attrIndex("rel") < 0) token.attrPush(["rel", "noreferrer noopener"]);
  return self.renderToken(tokens, index, options);
};

const renderHeadingOpen: RendererRule = (tokens, index, options, _env, self) => {
  const token = tokens[index]!;
  if (token.map) token.attrSet("data-line", String(token.map[0] + 1));
  return self.renderToken(tokens, index, options);
};

const renderImage: RendererRule = (tokens, index) => {
  const token = tokens[index]!;
  const source = String(token.attrGet("src") ?? "");
  const alt = token.content || "";
  const isRenderable = /^(?:https?:|data:image\/)/i.test(source);
  if (!isRenderable) {
    const label = alt ? `图片：${alt}` : "图片";
    return `<span class="sol-image-missing" title="${escapeHtml(source)}">${escapeHtml(label)}</span>`;
  }
  return `<img src="${escapeHtml(source)}" alt="${escapeHtml(alt)}" loading="lazy" />`;
};

const renderFence: RendererRule = (tokens, index) => {
  const token = tokens[index]!;
  const rawLang = token.info.trim().split(/\s+/)[0] ?? "";
  const langLower = rawLang.toLowerCase();
  const rawCode = token.content.replace(/\n$/, "");
  const lineCount = rawCode ? rawCode.split("\n").length : 1;
  const label = rawLang ? languageLabel(langLower) : "Plain Text";
  const body = highlightBlock(rawCode, langLower);
  return (
    `<div class="sol-md-code-block">` +
    `<div class="sol-md-code-header">` +
    `<span class="sol-md-code-lang">${escapeHtml(label)}</span>` +
    `<span class="sol-md-code-meta">${lineCount} 行</span>` +
    `<button type="button" class="sol-md-code-copy" data-code-copy aria-label="复制代码" title="复制代码">${COPY_SVG}<span>复制</span></button>` +
    `</div>` +
    `<pre class="sol-md-code"><code data-raw="${escapeHtml(rawCode)}">${body}</code></pre>` +
    `</div>\n`
  );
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

const renderer = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: false,
  typographer: false,
});
renderer.renderer.rules.link_open = renderLinkOpen;
renderer.renderer.rules.heading_open = renderHeadingOpen;
renderer.renderer.rules.image = renderImage;
renderer.renderer.rules.fence = renderFence;
renderer.core.ruler.after("inline", "sol-task-list", taskListRule);

export function renderMarkdownHtml(source: string): string {
  return renderer.render(source);
}
