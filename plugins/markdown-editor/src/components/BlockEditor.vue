<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { sol } from "@sol/sdk";
import {
  Editor,
  defaultValueCtx,
  editorViewCtx,
  parserCtx,
  rootCtx,
  serializerCtx,
} from "@milkdown/kit/core";
import {
  codeBlockSchema,
  commonmark,
  createCodeBlockCommand,
  insertHrCommand,
  turnIntoTextCommand,
  wrapInBlockquoteCommand,
  wrapInBulletListCommand,
  wrapInHeadingCommand,
  wrapInOrderedListCommand,
} from "@milkdown/kit/preset/commonmark";
import {
  extendListItemSchemaForTask,
  gfm,
  insertTableCommand,
  setAlignCommand,
  toggleTaskListCommand,
} from "@milkdown/kit/preset/gfm";
import { clipboard } from "@milkdown/kit/plugin/clipboard";
import { cursor } from "@milkdown/kit/plugin/cursor";
import { history } from "@milkdown/kit/plugin/history";
import { listener, listenerCtx } from "@milkdown/kit/plugin/listener";
import { trailing } from "@milkdown/kit/plugin/trailing";
import { $inputRule, $prose, $view, callCommand } from "@milkdown/kit/utils";
import { setBlockType, toggleMark } from "@milkdown/kit/prose/commands";
import { InputRule } from "@milkdown/kit/prose/inputrules";
import { keymap } from "@milkdown/kit/prose/keymap";
import { Fragment, type Node as ProseNode } from "@milkdown/kit/prose/model";
import { Plugin, PluginKey, TextSelection } from "@milkdown/kit/prose/state";
import {
  TableMap,
  addColumnAfter,
  addRowAfter,
  columnResizing,
  deleteColumn,
  deleteRow,
  deleteTable,
  findTable,
} from "@milkdown/kit/prose/tables";
import {
  Decoration,
  DecorationSet,
  type EditorView,
  type NodeView,
} from "@milkdown/kit/prose/view";
import { findActiveMarkContext, tokenizeCodeBlock } from "../lib/typora.js";

/**
 * Typora 式实时预览编辑器（Milkdown / ProseMirror 内核）。
 * - 光标进入标题时显示 `# ` 语法前缀，进入行内格式时展开两侧 Markdown 标记并支持点击标记就地编辑源码；
 * - 代码块内置实时语法高亮与右下角语言标识编辑；
 * - 表格内置浮动工具条（增删行列、列对齐）；
 * - 空行占位提示零空间占用，输入/拼音合成即刻消失。
 */
const props = defineProps<{
  docKey: string;
  markdown: string;
}>();

const emit = defineEmits<{
  update: [markdown: string];
  "open-link": [href: string];
  menu: [x: number, y: number];
  "search-count": [count: number];
}>();

const shell = ref<HTMLElement | null>(null);
const container = ref<HTMLElement | null>(null);
const editor = shallowRef<Editor | null>(null);
const tableBar = ref<{ top: number; left: number } | null>(null);
let creating = 0;
let activeInlineCommit: (() => void) | null = null;

/* ---------- 文内搜索高亮（ProseMirror 装饰器） ---------- */

interface SearchHighlightState {
  query: string;
  activeIndex: number;
  caseSensitive: boolean;
}

const searchKey = new PluginKey<SearchHighlightState>("sol-search-highlight");
let pendingSearch: SearchHighlightState = { query: "", activeIndex: 0, caseSensitive: false };
let pendingSearchScroll = false;

function findProseMatches(
  doc: ProseNode,
  query: string,
  caseSensitive: boolean,
): Array<{ from: number; to: number }> {
  if (!query) return [];
  const needle = caseSensitive ? query : query.toLowerCase();
  const matches: Array<{ from: number; to: number }> = [];

  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const chunks: Array<{ text: string; pos: number }> = [];
    let full = "";
    node.forEach((child, offset) => {
      if (child.isText && child.text) {
        chunks.push({ text: child.text, pos: pos + 1 + offset });
        full += child.text;
      } else if (child.isLeaf) {
        // 用占位符隔开内联非文本节点（如图片、硬换行），避免误跨节点匹配。
        chunks.push({ text: "\uFFFC", pos: pos + 1 + offset });
        full += "\uFFFC";
      }
    });
    if (!full) return false;
    const haystack = caseSensitive ? full : full.toLowerCase();
    const mapOffset = (index: number): number => {
      let remaining = index;
      for (const chunk of chunks) {
        if (remaining < chunk.text.length) return chunk.pos + remaining;
        remaining -= chunk.text.length;
      }
      const last = chunks[chunks.length - 1];
      return last ? last.pos + last.text.length : pos + 1;
    };

    let cursor = 0;
    while (cursor <= haystack.length - needle.length) {
      const found = haystack.indexOf(needle, cursor);
      if (found < 0) break;
      const from = mapOffset(found);
      const to = mapOffset(found + needle.length - 1) + 1;
      matches.push({ from, to });
      cursor = found + needle.length;
    }
    return false;
  });

  return matches;
}

const searchHighlightPlugin = $prose(
  () =>
    new Plugin<SearchHighlightState>({
      key: searchKey,
      state: {
        init: () => ({ ...pendingSearch }),
        apply(tr, value) {
          const meta = tr.getMeta(searchKey) as SearchHighlightState | undefined;
          return meta ?? value;
        },
      },
      props: {
        decorations(state) {
          const current = searchKey.getState(state);
          if (!current?.query) return null;
          const matches = findProseMatches(state.doc, current.query, current.caseSensitive);
          if (!matches.length) return null;
          const active = ((current.activeIndex % matches.length) + matches.length) % matches.length;
          return DecorationSet.create(
            state.doc,
            matches.map((match, index) =>
              Decoration.inline(match.from, match.to, {
                class: index === active ? "sol-search-match is-current" : "sol-search-match",
              }),
            ),
          );
        },
      },
    }),
);

/* ---------- 空行占位提示（不占空间、输入与拼音合成即消失） ---------- */

const hintKey = new PluginKey<{ composing: boolean }>("sol-empty-line-hint");

const emptyLineHint = $prose(
  () =>
    new Plugin<{ composing: boolean }>({
      key: hintKey,
      state: {
        init: () => ({ composing: false }),
        apply(tr, value) {
          const meta = tr.getMeta(hintKey) as { composing?: boolean } | undefined;
          if (typeof meta?.composing === "boolean") return { composing: meta.composing };
          return value;
        },
      },
      props: {
        handleDOMEvents: {
          compositionstart(view) {
            view.dispatch(view.state.tr.setMeta(hintKey, { composing: true }));
            return false;
          },
          compositionend(view) {
            view.dispatch(view.state.tr.setMeta(hintKey, { composing: false }));
            return false;
          },
        },
        decorations(state) {
          if (hintKey.getState(state)?.composing) return null;
          const { doc, selection } = state;
          const caret = selection instanceof TextSelection && selection.$cursor;
          // 只在正文顶层段落的空行提示，避免污染代码块、标题、列表项和表格单元格。
          if (!caret || caret.depth !== 1 || caret.parent.type.name !== "paragraph") return null;
          const before = caret.nodeBefore;
          const after = caret.nodeAfter;
          if (before && before.type.name !== "hardbreak" && !before.text?.endsWith("\n"))
            return null;
          if (after && after.type.name !== "hardbreak" && !after.text?.startsWith("\n"))
            return null;
          if (!caret.parent.content.size) {
            const emptyDoc = doc.firstChild === caret.parent && doc.childCount === 1;
            return DecorationSet.create(doc, [
              Decoration.node(caret.before(), caret.after(), {
                class: `sol-hint-line sol-line-hint${emptyDoc ? " is-empty-document" : ""}`,
              }),
            ]);
          }
          return DecorationSet.create(doc, [
            Decoration.node(caret.before(), caret.after(), { class: "sol-hint-line" }),
            Decoration.widget(
              caret.pos,
              () => {
                const hint = document.createElement("span");
                hint.className = "sol-line-hint sol-hint-anchor";
                hint.setAttribute("aria-hidden", "true");
                return hint;
              },
              { side: -1, marks: [], key: "empty-line" },
            ),
          ]);
        },
      },
    }),
);

/* ---------- 任务列表复选框 ---------- */

/** gfm 的任务列表只输出 data 属性；nodeView 补上真实可点击的 checkbox。 */
const taskListItemView = $view(extendListItemSchemaForTask[1], () => {
  return (node: ProseNode, view: EditorView, getPos: () => number | undefined): NodeView => {
    const dom = document.createElement("li");
    const box = document.createElement("input");
    box.type = "checkbox";
    box.contentEditable = "false";
    const content = document.createElement("div");
    dom.append(box, content);

    const sync = (target: ProseNode): void => {
      const attrs = target.attrs as Record<string, unknown>;
      const isTask = attrs.checked != null;
      dom.dataset.itemType = isTask ? "task" : "";
      dom.dataset.label = String(attrs.label ?? "");
      dom.dataset.listType = String(attrs.listType ?? "");
      dom.dataset.spread = String(attrs.spread ?? false);
      dom.dataset.checked = String(Boolean(attrs.checked));
      box.checked = Boolean(attrs.checked);
      box.style.display = isTask ? "" : "none";
    };
    sync(node);

    box.addEventListener("mousedown", (event) => event.preventDefault());
    box.addEventListener("click", (event) => {
      event.preventDefault();
      const pos = getPos();
      if (pos == null) return;
      // 不读 box.checked：浏览器可能已完成原生切换，以文档节点属性为准取反。
      const current = node.attrs.checked == null ? false : Boolean(node.attrs.checked);
      view.dispatch(
        view.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked: !current }),
      );
    });

    return {
      dom,
      contentDOM: content,
      update: (updated: ProseNode) => {
        if (updated.type.name !== node.type.name) return false;
        node = updated;
        sync(updated);
        return true;
      },
    };
  };
});

/* ---------- Typora 式代码块（右下角语言标识 + 实时语法高亮） ---------- */

const codeBlockView = $view(codeBlockSchema.node, () => {
  return (node: ProseNode, view: EditorView, getPos: () => number | undefined): NodeView => {
    const wrap = document.createElement("div");
    wrap.className = "sol-code-wrap";

    const pre = document.createElement("pre");
    const code = document.createElement("code");
    code.spellcheck = false;
    pre.append(code);

    const lang = document.createElement("input");
    lang.type = "text";
    lang.className = "sol-code-lang";
    lang.contentEditable = "false";
    lang.placeholder = "纯文本";
    lang.spellcheck = false;
    lang.setAttribute("aria-label", "代码块语言");

    const sync = (target: ProseNode): void => {
      const value = String(target.attrs.language ?? "");
      pre.dataset.language = value;
      if (document.activeElement !== lang) lang.value = value;
    };
    sync(node);

    const applyLanguage = (): void => {
      const pos = getPos();
      if (pos == null) return;
      const next = lang.value.trim();
      if (next === String(node.attrs.language ?? "")) return;
      view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, language: next }));
    };

    lang.addEventListener("input", applyLanguage);
    lang.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === "Escape") {
        event.preventDefault();
        applyLanguage();
        view.focus();
      }
    });

    wrap.append(pre, lang);

    return {
      dom: wrap,
      contentDOM: code,
      update: (updated: ProseNode) => {
        if (updated.type.name !== node.type.name) return false;
        node = updated;
        sync(updated);
        return true;
      },
      stopEvent: (event) => event.target === lang,
      ignoreMutation: (mutation) => mutation.target === lang || !pre.contains(mutation.target),
    };
  };
});

const codeHighlightPlugin = $prose(
  () =>
    new Plugin({
      props: {
        decorations(state) {
          const decorations: Decoration[] = [];
          state.doc.descendants((node, pos) => {
            if (node.type.name !== "code_block") return true;
            const language = String(node.attrs.language ?? "");
            if (!language) return false;
            const tokens = tokenizeCodeBlock(node.textContent, language);
            const contentStart = pos + 1;
            for (const token of tokens) {
              decorations.push(
                Decoration.inline(contentStart + token.from, contentStart + token.to, {
                  class: token.className,
                }),
              );
            }
            return false;
          });
          return decorations.length ? DecorationSet.create(state.doc, decorations) : null;
        },
      },
    }),
);

/* ---------- Typora 式实时行内语法展开、源码编辑与标题前缀 ---------- */

interface InlineEditState {
  from: number;
  to: number;
  initial: string;
  caretSide: "start" | "end";
}

type TyporaPluginMeta = { type: "open"; edit: InlineEditState } | { type: "close" };

const typoraKey = new PluginKey<{ inlineEdit: InlineEditState | null }>("sol-typora-live");

function measureInputWidth(value: string): string {
  let units = 0;
  for (const char of value) {
    units += char.charCodeAt(0) > 127 ? 2 : 1;
  }
  return `${Math.max(4, units + 1.5)}ch`;
}

function serializeInlineSlice(
  editorInstance: Editor,
  doc: ProseNode,
  from: number,
  to: number,
): string {
  return editorInstance.action((ctx) => {
    const serializer = ctx.get(serializerCtx);
    const paragraphType = doc.type.schema.nodes.paragraph!;
    const docType = doc.type.schema.nodes.doc!;
    const slice = doc.slice(from, to).content;
    const tempDoc = docType.create(null, paragraphType.create(null, slice));
    return serializer(tempDoc).trim();
  });
}

function parseInlineMarkdown(
  editorInstance: Editor,
  markdown: string,
  fallbackSchema: ProseNode["type"]["schema"],
): Fragment {
  if (!markdown) return Fragment.empty;
  return editorInstance.action((ctx) => {
    const parser = ctx.get(parserCtx);
    const leading = markdown.match(/^\s+/)?.[0] ?? "";
    const trailingSpace = markdown.match(/\s+$/)?.[0] ?? "";
    const core = markdown.trim();
    if (!core) return Fragment.from(fallbackSchema.text(markdown));
    const parsed = parser(core);
    const first = parsed.firstChild;
    const nodes: ProseNode[] = [];
    if (leading) nodes.push(fallbackSchema.text(leading));
    if (first && first.isTextblock && first.content.size > 0) {
      first.content.forEach((child) => nodes.push(child));
    } else {
      nodes.push(fallbackSchema.text(core));
    }
    if (trailingSpace) nodes.push(fallbackSchema.text(trailingSpace));
    return Fragment.fromArray(nodes);
  });
}

function openInlineSourceEditor(
  view: EditorView,
  from: number,
  to: number,
  caretSide: "start" | "end",
): void {
  const instance = editor.value;
  if (!instance) return;
  const initial = serializeInlineSlice(instance, view.state.doc, from, to);
  view.dispatch(
    view.state.tr.setMeta(typoraKey, {
      type: "open",
      edit: { from, to, initial, caretSide },
    } satisfies TyporaPluginMeta),
  );
}

const typoraLivePlugin = $prose(
  () =>
    new Plugin<{ inlineEdit: InlineEditState | null }>({
      key: typoraKey,
      state: {
        init: () => ({ inlineEdit: null }),
        apply(tr, value) {
          const meta = tr.getMeta(typoraKey) as TyporaPluginMeta | undefined;
          if (meta?.type === "open") return { inlineEdit: meta.edit };
          if (meta?.type === "close") return { inlineEdit: null };
          if (!value.inlineEdit) return value;
          if (tr.docChanged) {
            return { inlineEdit: null };
          }
          return value;
        },
      },
      view() {
        return {
          update(view) {
            syncTableToolbar(view);
          },
          destroy() {
            tableBar.value = null;
            activeInlineCommit = null;
          },
        };
      },
      props: {
        decorations(state) {
          const pluginState = typoraKey.getState(state);
          const inlineEdit = pluginState?.inlineEdit ?? null;
          const decorations: Decoration[] = [];

          // 1. 正在就地编辑行内 Markdown 源码：隐藏原渲染片段并挂载内联输入框。
          if (
            inlineEdit &&
            inlineEdit.from < inlineEdit.to &&
            inlineEdit.to <= state.doc.content.size
          ) {
            decorations.push(
              Decoration.inline(inlineEdit.from, inlineEdit.to, {
                class: "sol-inline-editing-hidden",
              }),
            );
            decorations.push(
              Decoration.widget(
                inlineEdit.from,
                (view) => {
                  const input = document.createElement("input");
                  input.type = "text";
                  input.className = "sol-inline-source";
                  input.setAttribute("aria-label", "行内 Markdown");
                  input.spellcheck = false;
                  input.value = inlineEdit.initial;
                  input.style.width = measureInputWidth(inlineEdit.initial);

                  let finished = false;
                  const commit = (refocus: boolean): void => {
                    if (finished) return;
                    finished = true;
                    activeInlineCommit = null;
                    const instance = editor.value;
                    const nextText = input.value;
                    const current = typoraKey.getState(view.state)?.inlineEdit;
                    if (!current) return;
                    if (!instance || nextText === current.initial) {
                      view.dispatch(
                        view.state.tr.setMeta(typoraKey, {
                          type: "close",
                        } satisfies TyporaPluginMeta),
                      );
                      if (refocus) view.focus();
                      return;
                    }
                    const fragment = parseInlineMarkdown(instance, nextText, view.state.schema);
                    const tr = view.state.tr
                      .replaceWith(current.from, current.to, fragment)
                      .setMeta(typoraKey, { type: "close" } satisfies TyporaPluginMeta);
                    if (refocus) {
                      const targetPos = Math.min(current.from + fragment.size, tr.doc.content.size);
                      tr.setSelection(TextSelection.near(tr.doc.resolve(targetPos)));
                    }
                    view.dispatch(tr);
                    if (refocus) view.focus();
                  };

                  const cancel = (): void => {
                    if (finished) return;
                    finished = true;
                    activeInlineCommit = null;
                    const current = typoraKey.getState(view.state)?.inlineEdit;
                    if (!current) return;
                    const tr = view.state.tr.setMeta(typoraKey, {
                      type: "close",
                    } satisfies TyporaPluginMeta);
                    const pos = Math.min(current.to, tr.doc.content.size);
                    tr.setSelection(TextSelection.near(tr.doc.resolve(pos)));
                    view.dispatch(tr);
                    view.focus();
                  };

                  activeInlineCommit = () => commit(false);

                  input.addEventListener("input", () => {
                    input.style.width = measureInputWidth(input.value);
                  });
                  input.addEventListener("keydown", (event) => {
                    if (event.isComposing) return;
                    if (event.key === "Enter") {
                      event.preventDefault();
                      event.stopPropagation();
                      commit(true);
                      return;
                    }
                    if (event.key === "Escape") {
                      event.preventDefault();
                      event.stopPropagation();
                      cancel();
                      return;
                    }
                    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
                      // 先提交并刷新防抖，再让 Ctrl+S 冒泡给宿主执行保存。
                      commit(true);
                      flush();
                    }
                  });
                  input.addEventListener("blur", () => {
                    commit(false);
                  });

                  queueMicrotask(() => {
                    if (finished || !input.isConnected) return;
                    input.focus({ preventScroll: true });
                    const pos = inlineEdit.caretSide === "start" ? 0 : input.value.length;
                    input.setSelectionRange(pos, pos);
                  });

                  return input;
                },
                {
                  side: -1,
                  key: `inline-source-${inlineEdit.from}-${inlineEdit.to}`,
                  stopEvent: () => true,
                  ignoreSelection: true,
                },
              ),
            );
            return DecorationSet.create(state.doc, decorations);
          }

          const { selection } = state;
          const caret = selection instanceof TextSelection && selection.$cursor;
          if (!caret || !caret.parent.isTextblock) return null;

          // 2. 光标位于标题时展示 Typora 式 `# ` 语法前缀。
          if (caret.parent.type.name === "heading") {
            const level = Math.max(1, Math.min(6, Number(caret.parent.attrs.level ?? 1)));
            decorations.push(
              Decoration.node(caret.before(), caret.after(), {
                class: "sol-heading-active",
                "data-heading-marker": "#".repeat(level),
              }),
            );
          }

          // 3. 光标进入或紧贴行内格式时，在两侧展开 Markdown 标记；点击标记即切入行内源码编辑。
          const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
          if (active) {
            active.spans.forEach((span, index) => {
              const openWidget = Decoration.widget(
                span.from,
                (view) => {
                  const el = document.createElement("span");
                  el.className = "sol-inline-marker";
                  el.textContent = span.open;
                  el.title = "点击编辑行内 Markdown";
                  el.addEventListener("mousedown", (event) => event.preventDefault());
                  el.addEventListener("click", (event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    openInlineSourceEditor(view, active.outerFrom, active.outerTo, "start");
                  });
                  return el;
                },
                {
                  side: -10 + index,
                  marks: [],
                  key: `m-open-${span.mark.type.name}-${span.from}-${span.to}`,
                  stopEvent: (event) => event.type === "mousedown" || event.type === "click",
                },
              );
              const closeWidget = Decoration.widget(
                span.to,
                (view) => {
                  const el = document.createElement("span");
                  el.className = "sol-inline-marker";
                  el.textContent = span.close;
                  el.title = "点击编辑行内 Markdown";
                  el.addEventListener("mousedown", (event) => event.preventDefault());
                  el.addEventListener("click", (event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    openInlineSourceEditor(view, active.outerFrom, active.outerTo, "end");
                  });
                  return el;
                },
                {
                  side: 10 - index,
                  marks: [],
                  key: `m-close-${span.mark.type.name}-${span.from}-${span.to}`,
                  stopEvent: (event) => event.type === "mousedown" || event.type === "click",
                },
              );
              decorations.push(openWidget, closeWidget);
            });
          }

          return decorations.length ? DecorationSet.create(state.doc, decorations) : null;
        },
      },
    }),
);

/* ---------- 任务列表快捷输入（兼容 `- [] ` 无空格写法与 IME 整段提交） ---------- */

const taskListInputRule = $inputRule(
  () =>
    new InputRule(/^(?:-\s*)?\[(?<checked>x|X|\s*)\]\s$/, (state, match, start, end) => {
      const pos = state.doc.resolve(start);
      let depth = pos.depth;
      while (depth > 0 && pos.node(depth).type.name !== "list_item") {
        depth -= 1;
      }
      const listItem = depth > 0 ? pos.node(depth) : null;
      const checked = (match.groups?.checked ?? "").toLowerCase() === "x";
      if (listItem) {
        if (listItem.attrs.checked != null || match[0].startsWith("-")) return null;
        return state.tr.deleteRange(start, end).setNodeMarkup(pos.before(depth), undefined, {
          ...listItem.attrs,
          checked,
        });
      }
      if (!match[0].startsWith("-")) return null;
      const paragraph = pos.parent;
      if (paragraph.type.name !== "paragraph" || start !== pos.start(pos.depth)) return null;
      const bulletListType = state.schema.nodes.bullet_list;
      const listItemType = state.schema.nodes.list_item;
      if (!bulletListType || !listItemType) return null;
      const tr = state.tr.deleteRange(start, end);
      const mapped = tr.doc.resolve(tr.mapping.map(start));
      const range = mapped.blockRange(mapped);
      if (!range) return null;
      return tr.wrap(range, [{ type: bulletListType }, { type: listItemType, attrs: { checked } }]);
    }),
);

/* ---------- Typora 行内链接快捷输入 `[文字](url)` ---------- */

const linkInputRule = $inputRule((ctx) => {
  void ctx;
  return new InputRule(
    /(?<!!)\[([^\]]+)\]\(([^)\s]+)(?:\s+"([^"]+)")?\)$/,
    (state, match, start, end) => {
      const label = match[1];
      const href = match[2];
      const title = match[3] ?? null;
      const linkMark = state.schema.marks.link;
      if (!label || !href || !linkMark) return null;
      const mark = linkMark.create({ href, title });
      return state.tr
        .replaceWith(start, end, state.schema.text(label, [mark]))
        .removeStoredMark(linkMark);
    },
  );
});

/* ---------- Typora 常用快捷键（Ctrl+0~6 标题、Ctrl+` 行内代码、Ctrl+K 链接、代码块 Tab） ---------- */

const typoraKeymap = $prose(() =>
  keymap({
    "Mod-0": (state, dispatch) => {
      const paragraph = state.schema.nodes.paragraph;
      return paragraph ? setBlockType(paragraph)(state, dispatch) : false;
    },
    "Mod-1": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 1 })(state, dispatch) : false;
    },
    "Mod-2": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 2 })(state, dispatch) : false;
    },
    "Mod-3": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 3 })(state, dispatch) : false;
    },
    "Mod-4": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 4 })(state, dispatch) : false;
    },
    "Mod-5": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 5 })(state, dispatch) : false;
    },
    "Mod-6": (state, dispatch) => {
      const heading = state.schema.nodes.heading;
      return heading ? setBlockType(heading, { level: 6 })(state, dispatch) : false;
    },
    "Mod-`": (state, dispatch) => {
      const code = state.schema.marks.inlineCode;
      return code ? toggleMark(code)(state, dispatch) : false;
    },
    "Mod-k": (state, dispatch, view) => {
      if (!view) return false;
      const link = state.schema.marks.link;
      if (!link) return false;
      const { selection } = state;
      if (selection instanceof TextSelection && selection.$cursor) {
        const caret = selection.$cursor;
        const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
        if (active && active.spans.some((s) => s.mark.type === link)) {
          openInlineSourceEditor(view, active.outerFrom, active.outerTo, "end");
          return true;
        }
        if (dispatch) {
          const from = caret.pos;
          const label = "链接";
          const mark = link.create({ href: "https://" });
          dispatch(state.tr.insert(from, state.schema.text(label, [mark])));
          openInlineSourceEditor(view, from, from + label.length, "end");
        }
        return true;
      }
      if (!selection.empty && dispatch) {
        const { from, to } = selection;
        dispatch(state.tr.addMark(from, to, link.create({ href: "https://" })));
        openInlineSourceEditor(view, from, to, "end");
        return true;
      }
      return false;
    },
    Tab: (state, dispatch) => {
      if (state.selection.$from.parent.type.name !== "code_block") return false;
      if (dispatch) dispatch(state.tr.insertText("  "));
      return true;
    },
  }),
);

/* ---------- 表格浮动工具条 ---------- */

function syncTableToolbar(view: EditorView): void {
  const host = shell.value;
  if (!host) {
    tableBar.value = null;
    return;
  }
  const found = findTable(view.state.selection.$from);
  if (!found) {
    tableBar.value = null;
    return;
  }
  const dom = view.nodeDOM(found.pos);
  const tableEl =
    dom instanceof HTMLElement ? (dom.closest("table") ?? dom.querySelector("table")) : null;
  if (!tableEl) {
    tableBar.value = null;
    return;
  }
  const hostRect = host.getBoundingClientRect();
  const tableRect = tableEl.getBoundingClientRect();
  const spaceAbove = tableRect.top - hostRect.top;
  tableBar.value = {
    top: spaceAbove >= 32 ? spaceAbove - 28 : tableRect.bottom - hostRect.top + 6,
    left: Math.max(0, (tableRect.left + tableRect.right) / 2 - hostRect.left),
  };
}

type TableAction =
  | "add-row"
  | "add-col"
  | "del-row"
  | "del-col"
  | "del-table"
  | "align-left"
  | "align-center"
  | "align-right";

function runTableAction(action: TableAction): void {
  const instance = editor.value;
  if (!instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const { state, dispatch } = view;
    switch (action) {
      case "add-row":
        addRowAfter(state, dispatch);
        break;
      case "add-col":
        addColumnAfter(state, dispatch);
        break;
      case "del-row":
        deleteRow(state, dispatch);
        break;
      case "del-col":
        deleteColumn(state, dispatch);
        break;
      case "del-table":
        deleteTable(state, dispatch);
        break;
      case "align-left":
        callCommand(setAlignCommand.key, "left")(ctx);
        break;
      case "align-center":
        callCommand(setAlignCommand.key, "center")(ctx);
        break;
      case "align-right":
        callCommand(setAlignCommand.key, "right")(ctx);
        break;
    }
    view.focus();
  });
  flush();
}

/* ---------- 编辑器构建与生命周期 ---------- */

const MIN_TABLE_COL_WIDTH = 64;
const TABLE_WIDTH_STORAGE_PREFIX = "md:table-widths:";
const tableWidthCache = new Map<string, number[][] | null>();

function isValidTableWidths(value: unknown): value is number[][] {
  return (
    Array.isArray(value) &&
    value.every(
      (row) =>
        Array.isArray(row) &&
        row.every((cell) => typeof cell === "number" && Number.isFinite(cell)),
    )
  );
}

async function loadSavedTableWidths(docKey: string): Promise<number[][] | null> {
  if (tableWidthCache.has(docKey)) return tableWidthCache.get(docKey) ?? null;
  try {
    const raw = await sol.storage.get(`${TABLE_WIDTH_STORAGE_PREFIX}${docKey}`);
    const parsed = isValidTableWidths(raw) ? raw : null;
    tableWidthCache.set(docKey, parsed);
    return parsed;
  } catch {
    return null;
  }
}

function saveTableWidths(docKey: string, doc: ProseNode): void {
  const all: number[][] = [];
  doc.descendants((node) => {
    if (node.type.name !== "table") return true;
    const firstRow = node.firstChild;
    if (!firstRow) {
      all.push([]);
      return false;
    }
    const rowWidths: number[] = [];
    firstRow.forEach((cell) => {
      const w = Array.isArray(cell.attrs.colwidth) ? cell.attrs.colwidth[0] : undefined;
      rowWidths.push(typeof w === "number" && Number.isFinite(w) ? Math.round(w) : 0);
    });
    all.push(rowWidths);
    return false;
  });
  const key = `${TABLE_WIDTH_STORAGE_PREFIX}${docKey}`;
  const hasWidths = all.some((row) => row.some((w) => w > 0));
  tableWidthCache.set(docKey, hasWidths ? all : null);
  void (hasWidths ? sol.storage.set(key, all) : sol.storage.remove(key)).catch(() => {
    // Ignore storage persistence errors
  });
}

function readTableColWidths(tableNode: ProseNode): (number | null)[] {
  const widths: (number | null)[] = [];
  const firstRow = tableNode.firstChild;
  if (!firstRow) return widths;
  firstRow.forEach((cell) => {
    const span = typeof cell.attrs.colspan === "number" ? cell.attrs.colspan : 1;
    const cw = Array.isArray(cell.attrs.colwidth) ? cell.attrs.colwidth : null;
    for (let i = 0; i < span; i++) {
      const v = cw?.[i];
      widths.push(typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.round(v) : null);
    }
  });
  return widths;
}

function balanceColumnWidths(
  oldWidths: (number | null)[],
  newWidths: (number | null)[],
  maxTotalWidth: number,
): number[] | null {
  const cols = newWidths.length;
  if (cols === 0) return null;
  let changedIdx = -1;
  for (let i = 0; i < cols; i++) {
    if (oldWidths[i] !== newWidths[i]) {
      changedIdx = i;
      break;
    }
  }
  if (changedIdx < 0) return null;

  const fallback = Math.max(MIN_TABLE_COL_WIDTH, Math.floor(maxTotalWidth / cols));
  const resolved = newWidths.map((w, idx) =>
    Math.max(MIN_TABLE_COL_WIDTH, w ?? oldWidths[idx] ?? fallback),
  );

  const maxForOne = Math.max(MIN_TABLE_COL_WIDTH, maxTotalWidth - (cols - 1) * MIN_TABLE_COL_WIDTH);
  resolved[changedIdx] = Math.min(maxForOne, resolved[changedIdx]!);

  let total = resolved.reduce((sum, w) => sum + w, 0);
  if (total > maxTotalWidth) {
    let excess = total - maxTotalWidth;
    const order: number[] = [];
    for (let i = changedIdx + 1; i < cols; i++) order.push(i);
    for (let i = changedIdx - 1; i >= 0; i--) order.push(i);
    for (const idx of order) {
      if (excess <= 0) break;
      const room = resolved[idx]! - MIN_TABLE_COL_WIDTH;
      if (room > 0) {
        const take = Math.min(room, excess);
        resolved[idx] = resolved[idx]! - take;
        excess -= take;
      }
    }
    total = resolved.reduce((sum, w) => sum + w, 0);
    if (total > maxTotalWidth) {
      resolved[changedIdx] = Math.max(
        MIN_TABLE_COL_WIDTH,
        resolved[changedIdx]! - (total - maxTotalWidth),
      );
    }
  }
  return resolved;
}

function applyWidthsToTable(
  tr: ReturnType<EditorView["state"]["tr"]["setNodeMarkup"]>,
  tableNode: ProseNode,
  tablePos: number,
  widths: number[],
): boolean {
  const map = TableMap.get(tableNode);
  let modified = false;
  const visited = new Set<number>();
  for (let row = 0; row < map.height; row++) {
    for (let col = 0; col < map.width; col++) {
      const relPos = map.map[row * map.width + col]!;
      if (visited.has(relPos)) continue;
      visited.add(relPos);
      const cellPos = tablePos + 1 + relPos;
      const cell = tr.doc.nodeAt(cellPos);
      if (!cell) continue;
      const span = typeof cell.attrs.colspan === "number" ? cell.attrs.colspan : 1;
      const nextColWidth = widths.slice(col, col + span);
      const prevColWidth = Array.isArray(cell.attrs.colwidth) ? cell.attrs.colwidth : null;
      const same =
        prevColWidth !== null &&
        prevColWidth.length === nextColWidth.length &&
        prevColWidth.every((v, idx) => v === nextColWidth[idx]);
      if (!same) {
        tr.setNodeMarkup(cellPos, undefined, { ...cell.attrs, colwidth: nextColWidth });
        modified = true;
      }
    }
  }
  return modified;
}

async function restoreTableWidths(
  instance: Editor,
  docKey: string,
  buildId: number,
): Promise<void> {
  const saved = await loadSavedTableWidths(docKey);
  if (!saved || saved.length === 0) return;
  if (buildId !== creating || editor.value !== instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const tr = view.state.tr;
    let tableIndex = 0;
    let changed = false;
    view.state.doc.descendants((node, pos) => {
      if (node.type.name !== "table") return true;
      const widths = saved[tableIndex++];
      const map = TableMap.get(node);
      if (widths && widths.length === map.width && widths.every((w) => w >= MIN_TABLE_COL_WIDTH)) {
        if (applyWidthsToTable(tr, node, pos, widths)) {
          changed = true;
        }
      }
      return false;
    });
    if (changed) {
      tr.setMeta("addToHistory", false);
      tr.setMeta("solTableRestore", true);
      view.dispatch(tr);
    }
  });
}

const tableResizePlugin = $prose(() =>
  columnResizing({ handleWidth: 5, cellMinWidth: MIN_TABLE_COL_WIDTH }),
);

const tableColumnGuardKey = new PluginKey("solTableColumnGuard");
const tableColumnGuardPlugin = $prose(
  () =>
    new Plugin({
      key: tableColumnGuardKey,
      appendTransaction(transactions, oldState, newState) {
        if (!transactions.some((tr) => tr.docChanged)) return null;
        if (
          transactions.some((tr) => tr.getMeta("solTableGuard") || tr.getMeta("solTableRestore"))
        ) {
          return null;
        }
        const hostEl = container.value?.querySelector<HTMLElement>(".editor");
        const style = hostEl ? getComputedStyle(hostEl) : null;
        const padX = style
          ? (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0)
          : 0;
        const maxTotalWidth = Math.max(
          MIN_TABLE_COL_WIDTH * 2,
          Math.floor((hostEl?.clientWidth ?? 760) - padX - 2),
        );

        const oldTables: ProseNode[] = [];
        oldState.doc.descendants((node) => {
          if (node.type.name === "table") {
            oldTables.push(node);
            return false;
          }
          return true;
        });

        const tr = newState.tr;
        let modified = false;
        let tableIdx = 0;
        let anyColWidthChanged = false;

        newState.doc.descendants((node, pos) => {
          if (node.type.name !== "table") return true;
          const oldNode = oldTables[tableIdx++];
          if (!oldNode) return false;
          const oldW = readTableColWidths(oldNode);
          const newW = readTableColWidths(node);
          if (oldW.length === newW.length && oldW.some((v, idx) => v !== newW[idx])) {
            anyColWidthChanged = true;
            const balanced = balanceColumnWidths(oldW, newW, maxTotalWidth);
            if (balanced && applyWidthsToTable(tr, node, pos, balanced)) {
              modified = true;
            }
          }
          return false;
        });

        if (anyColWidthChanged) {
          saveTableWidths(props.docKey, modified ? tr.doc : newState.doc);
        }
        if (!modified) return null;
        tr.setMeta("solTableGuard", true);
        tr.setMeta("addToHistory", false);
        return tr;
      },
    }),
);

async function build(markdown: string): Promise<void> {
  const root = container.value;
  if (!root) return;
  const id = ++creating;
  await destroy();
  try {
    const instance = await Editor.make()
      .config((ctx) => {
        ctx.set(rootCtx, root);
        ctx.set(defaultValueCtx, markdown);
        ctx.get(listenerCtx).markdownUpdated((_, nextMarkdown) => {
          if (id === creating) {
            emit("update", nextMarkdown);
            if (pendingSearch.query && editor.value) {
              emit("search-count", countSearchMatches());
            }
          }
        });
      })
      .use(commonmark)
      .use(tableResizePlugin)
      .use(tableColumnGuardPlugin)
      .use(gfm)
      .use(clipboard)
      .use(taskListItemView)
      .use(codeBlockView)
      .use(codeHighlightPlugin)
      .use(searchHighlightPlugin)
      .use(taskListInputRule)
      .use(linkInputRule)
      .use(typoraKeymap)
      .use(typoraLivePlugin)
      .use(emptyLineHint)
      .use(listener)
      .use(history)
      .use(cursor)
      .use(trailing)
      .create();
    if (id !== creating) {
      await instance.destroy();
      return;
    }
    editor.value = instance;
    void restoreTableWidths(instance, props.docKey, id);
    if (pendingSearch.query) {
      const count = setSearch(
        pendingSearch.query,
        pendingSearch.activeIndex,
        pendingSearch.caseSensitive,
        pendingSearchScroll,
      );
      emit("search-count", count);
      pendingSearchScroll = false;
    }
  } catch (cause) {
    if (id === creating) {
      console.error("[markdown-editor] 编辑器初始化失败", cause);
    }
  }
}

async function destroy(): Promise<void> {
  activeInlineCommit = null;
  tableBar.value = null;
  const current = editor.value;
  editor.value = null;
  if (!current) return;
  try {
    await current.destroy();
  } catch {
    // 销毁失败不影响重建。
  }
  // destroy 只移除视图，注入的节点需要手工清空，保证下一次挂载干净。
  if (container.value) container.value.replaceChildren();
}

function focus(atEnd = false): void {
  const instance = editor.value;
  if (instance && atEnd) {
    try {
      instance.action((ctx) => {
        const view = ctx.get(editorViewCtx);
        const endPos = Math.max(0, view.state.doc.content.size - 1);
        view.dispatch(
          view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(endPos), -1)),
        );
        view.focus();
      });
      return;
    } catch {
      // 退回 DOM 聚焦。
    }
  }
  const surface = container.value?.querySelector<HTMLElement>(".editor");
  surface?.focus({ preventScroll: true });
}

/** 立即提交行内源码编辑并把防抖中的 Markdown 更新发出去（切换标签/保存前调用）。 */
function flush(): void {
  activeInlineCommit?.();
  if (!editor.value) return;
  try {
    editor.value.action((ctx) => ctx.get(listenerCtx).flush());
  } catch {
    // 编辑器尚未就绪时忽略。
  }
}

type BlockKindTarget =
  | "paragraph"
  | "h1"
  | "h2"
  | "h3"
  | "quote"
  | "ul"
  | "ol"
  | "task"
  | "code"
  | "table"
  | "hr";

function transform(kind: BlockKindTarget): void {
  const instance = editor.value;
  if (!instance) return;
  const actions: Record<BlockKindTarget, () => void> = {
    paragraph: () => instance.action(callCommand(turnIntoTextCommand.key)),
    h1: () => instance.action(callCommand(wrapInHeadingCommand.key, 1)),
    h2: () => instance.action(callCommand(wrapInHeadingCommand.key, 2)),
    h3: () => instance.action(callCommand(wrapInHeadingCommand.key, 3)),
    quote: () => instance.action(callCommand(wrapInBlockquoteCommand.key)),
    ul: () => instance.action(callCommand(wrapInBulletListCommand.key)),
    ol: () => instance.action(callCommand(wrapInOrderedListCommand.key)),
    task: () => instance.action(callCommand(toggleTaskListCommand.key)),
    code: () => instance.action(callCommand(createCodeBlockCommand.key)),
    table: () => instance.action(callCommand(insertTableCommand.key, { row: 3, col: 3 })),
    hr: () => instance.action(callCommand(insertHrCommand.key)),
  };
  actions[kind]();
  flush();
}

function onHostClick(event: MouseEvent): void {
  const target = event.target as HTMLElement | null;
  if (target === container.value || target === shell.value) {
    focus(true);
    return;
  }
  const anchor = target?.closest("a");
  if (!anchor) return;
  // 普通点击拒绝跳转；Ctrl/Cmd+点击交给宿主在浏览器打开。
  if (!event.ctrlKey && !event.metaKey) {
    event.preventDefault();
    return;
  }
  event.preventDefault();
  emit("open-link", anchor.getAttribute("href") ?? "");
}

function onHostContextmenu(event: MouseEvent): void {
  const target = event.target as HTMLElement | null;
  if (!target?.closest(".editor")) return;
  if (target.closest("a")) return;
  event.preventDefault();
  emit("menu", event.clientX, event.clientY);
}

/** 外部直接改写内容（如文件重载）时替换文档，光标由内核处理。 */
watch(
  () => props.docKey,
  () => {
    void build(props.markdown);
  },
);

onMounted(() => {
  void build(props.markdown);
});

onBeforeUnmount(() => {
  creating += 1;
  void destroy();
});

function countSearchMatches(): number {
  const instance = editor.value;
  if (!instance || !pendingSearch.query) return 0;
  let count = 0;
  try {
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      count = findProseMatches(
        view.state.doc,
        pendingSearch.query,
        pendingSearch.caseSensitive,
      ).length;
    });
  } catch {
    return 0;
  }
  return count;
}

function setSearch(
  query: string,
  activeIndex: number,
  caseSensitive: boolean,
  scroll = true,
): number {
  pendingSearch = { query, activeIndex, caseSensitive };
  const instance = editor.value;
  if (!instance) {
    pendingSearchScroll = scroll && Boolean(query);
    return 0;
  }
  let count = 0;
  try {
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      count = query ? findProseMatches(view.state.doc, query, caseSensitive).length : 0;
      view.dispatch(view.state.tr.setMeta(searchKey, { query, activeIndex, caseSensitive }));
    });
    if (scroll && count > 0) {
      requestAnimationFrame(() => {
        const current = container.value?.querySelector<HTMLElement>(".sol-search-match.is-current");
        current?.scrollIntoView({ block: "center", behavior: "smooth" });
      });
    }
  } catch {
    return 0;
  }
  return count;
}

defineExpose({ focus, flush, transform, setSearch });
</script>

<template>
  <div ref="shell" class="sol-edit-shell" @click="onHostClick">
    <div
      ref="container"
      class="sol-markdown sol-preview sol-edit-host"
      @contextmenu="onHostContextmenu"
    ></div>
    <div
      v-if="tableBar"
      class="sol-table-bar"
      :style="{ top: `${tableBar.top}px`, left: `${tableBar.left}px` }"
      role="toolbar"
      aria-label="表格操作"
      @mousedown.prevent
    >
      <button
        type="button"
        class="sol-table-btn"
        title="在下方插入行"
        @click="runTableAction('add-row')"
      >
        +行
      </button>
      <button
        type="button"
        class="sol-table-btn"
        title="在右侧插入列"
        @click="runTableAction('add-col')"
      >
        +列
      </button>
      <span class="sol-table-sep" aria-hidden="true" />
      <button
        type="button"
        class="sol-table-btn"
        title="左对齐"
        @click="runTableAction('align-left')"
      >
        左
      </button>
      <button
        type="button"
        class="sol-table-btn"
        title="居中对齐"
        @click="runTableAction('align-center')"
      >
        中
      </button>
      <button
        type="button"
        class="sol-table-btn"
        title="右对齐"
        @click="runTableAction('align-right')"
      >
        右
      </button>
      <span class="sol-table-sep" aria-hidden="true" />
      <button
        type="button"
        class="sol-table-btn"
        title="删除当前行"
        @click="runTableAction('del-row')"
      >
        删行
      </button>
      <button
        type="button"
        class="sol-table-btn"
        title="删除当前列"
        @click="runTableAction('del-col')"
      >
        删列
      </button>
      <button
        type="button"
        class="sol-table-btn is-danger"
        title="删除表格"
        @click="runTableAction('del-table')"
      >
        删表
      </button>
    </div>
  </div>
</template>
