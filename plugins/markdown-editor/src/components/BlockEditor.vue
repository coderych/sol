<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { sol } from "@sol/sdk";
import { Editor, defaultValueCtx, editorViewCtx, rootCtx } from "@milkdown/kit/core";
import {
  codeBlockSchema,
  commonmark,
  createCodeBlockCommand,
  imageSchema,
  inlineCodeKeymap,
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
  tableKeymap,
  toggleTaskListCommand,
} from "@milkdown/kit/preset/gfm";
import { clipboard } from "@milkdown/kit/plugin/clipboard";
import { cursor } from "@milkdown/kit/plugin/cursor";
import { history } from "@milkdown/kit/plugin/history";
import { listener, listenerCtx } from "@milkdown/kit/plugin/listener";
import { trailing } from "@milkdown/kit/plugin/trailing";
import { $prose, $view, callCommand } from "@milkdown/kit/utils";
import { setBlockType, toggleMark } from "@milkdown/kit/prose/commands";
import type { Node as ProseNode } from "@milkdown/kit/prose/model";
import { Plugin, PluginKey, TextSelection } from "@milkdown/kit/prose/state";
import { TableMap, columnResizing, findTable } from "@milkdown/kit/prose/tables";
import {
  Decoration,
  DecorationSet,
  type EditorView,
  type NodeView,
} from "@milkdown/kit/prose/view";
import BlockHandle, { type BlockHandleAction } from "./editor/BlockHandle.vue";
import FormatToolbar, {
  type FormatActiveState,
  type InlineFormatAction,
} from "./editor/FormatToolbar.vue";
import ImageToolbar from "./editor/ImageToolbar.vue";
import LinkPopover from "./editor/LinkPopover.vue";
import QuickInsertMenu, { QUICK_INSERT_ITEMS } from "./editor/QuickInsertMenu.vue";
import TableToolbar, { type TableToolbarAction } from "./editor/TableToolbar.vue";
import { collapsedCodePreview, countCodeLines } from "../lib/code-folding.js";
import {
  cropImageToAsset,
  extractImagesFromTransfer,
  getCachedImageDisplayUrl,
  isSolImageRef,
  resolveImageDisplayUrl,
  rotateImageToAsset,
  storeImageBlob,
  storeImageDataUrl,
} from "../lib/image-assets.js";
import {
  computeResizedDimensions,
  mergeImageMeta,
  parseImageMeta,
  updateCropRect,
  type CropHandle,
  type ImageAlign,
  type ImageCropRect,
  type ImageRotation,
  type ImageStyle,
} from "../lib/image-meta.js";
import { filterLanguages, languageDisplayLabel, tokenizeCodeBlock } from "../lib/languages.js";
import {
  buildTableNode,
  clearInlineFormatting,
  createMarkTextInputRulesPlugin,
  createMarkTextKeymapPlugin,
  createMarkTextSmartInputPlugin,
  deleteBlockAt,
  duplicateBlockAt,
  execTableStructureAction,
  findTopLevelBlockAt,
  insertParagraphAround,
  moveTopLevelBlock,
  reorderTopLevelBlock,
  type BlockKindTarget,
} from "../lib/marktext-rules.js";
import { extractSlashTrigger, findActiveMarkContext } from "../lib/typora.js";

/**
 * MarkText 风格实时预览编辑器（ProseMirror / Milkdown 内核深度重构）：
 * - 核心编辑骨：智能 Enter / Backspace / 标题 # 升降级 / 表格导航 / 选区包裹 / 代码块缩进与配对；
 * - 交互层：`/` 快速插入面板、选区浮动格式条、行内链接悬浮编辑卡、左侧块手柄与拖拽排序、图片编辑卡；
 * - 代码块：折叠/展开、首行预览、行号槽、可搜索语言选择器、一键复制与实时多语言词法高亮；
 * - 写作模式：专注模式（弱化非当前块）与打字机模式（当前行垂直居中）。
 */
const props = withDefaults(
  defineProps<{
    docKey: string;
    markdown: string;
    focusMode?: boolean;
    typewriterMode?: boolean;
  }>(),
  {
    focusMode: false,
    typewriterMode: false,
  },
);

const emit = defineEmits<{
  update: [markdown: string];
  "open-link": [href: string];
  menu: [x: number, y: number];
  "search-count": [count: number];
  "code-blocks-change": [payload: { total: number; collapsed: number }];
}>();

const shell = ref<HTMLElement | null>(null);
const container = ref<HTMLElement | null>(null);
const editor = shallowRef<Editor | null>(null);
const quickInsertRef = ref<InstanceType<typeof QuickInsertMenu> | null>(null);
const imageToolbarRef = ref<InstanceType<typeof ImageToolbar> | null>(null);

let creating = 0;
let pendingFocus: { atEnd: boolean } | null = null;
let isMouseSelecting = false;
let typewriterRaf = 0;

/* ---------- 代码块折叠控制器注册表 ---------- */

interface CodeBlockController {
  getPos: () => number | undefined;
  getNodeSize: () => number;
  isCollapsed: () => boolean;
  setCollapsed: (next: boolean) => void;
}

const codeBlockControllers = new Set<CodeBlockController>();
let activeLangPickerCloser: (() => void) | null = null;

function notifyCodeBlockSummary(): void {
  let collapsed = 0;
  for (const ctrl of codeBlockControllers) {
    if (ctrl.isCollapsed()) collapsed += 1;
  }
  emit("code-blocks-change", { total: codeBlockControllers.size, collapsed });
}

function expandCodeBlockContaining(pos: number): void {
  for (const ctrl of codeBlockControllers) {
    const start = ctrl.getPos();
    if (start == null) continue;
    const end = start + ctrl.getNodeSize();
    if (pos >= start && pos <= end && ctrl.isCollapsed()) {
      ctrl.setCollapsed(false);
    }
  }
}

function foldAllCodeBlocks(collapsed: boolean): void {
  for (const ctrl of codeBlockControllers) {
    ctrl.setCollapsed(collapsed);
  }
  notifyCodeBlockSummary();
}

async function copyRawText(text: string): Promise<boolean> {
  try {
    await sol.clipboard.writeText(text);
    return true;
  } catch {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      return false;
    }
  }
}

/* ---------- 悬浮交互层状态 ---------- */

interface QuickInsertState {
  top: number;
  left: number;
  from: number;
  to: number;
  hardbreakBeforePos: number | null;
  query: string;
  activeIndex: number;
}

interface FormatBarState {
  top: number;
  left: number;
  active: FormatActiveState;
}

interface LinkPopoverState {
  top: number;
  left: number;
  from: number;
  to: number;
  label: string;
  href: string;
  editing: boolean;
}

interface TableBarState {
  top: number;
  left: number;
  alignment: "left" | "center" | "right" | null;
}

interface BlockHandleState {
  top: number;
  left: number;
  blockPos: number;
  blockIndex: number;
  badge: string;
  canMoveUp: boolean;
  canMoveDown: boolean;
}

interface SelectedImageState {
  top: number;
  left: number;
  pos: number;
  src: string;
  isLocalAsset: boolean;
  width: number;
  height: number;
  naturalWidth: number;
  naturalHeight: number;
  maxWidth: number;
  align: ImageAlign;
  styleKind: ImageStyle;
  link: string;
  hasCaption: boolean;
  cropping: boolean;
}

interface ImageNodeController {
  getPos: () => number | undefined;
  deselect: () => void;
  setCropping: (next: boolean) => void;
  isCropping: () => boolean;
  focusCaption: () => void;
  getDisplayUrl: () => string;
  getRenderedSize: () => {
    width: number;
    height: number;
    naturalWidth: number;
    naturalHeight: number;
  };
  refreshToolbar: () => void;
}

let activeImageController: ImageNodeController | null = null;

const quickInsert = ref<QuickInsertState | null>(null);
const formatBar = ref<FormatBarState | null>(null);
const linkPopover = ref<LinkPopoverState | null>(null);
const tableBar = ref<TableBarState | null>(null);
const blockHandle = ref<BlockHandleState | null>(null);
const blockMenuOpen = ref(false);
const dragDropLine = ref<{ top: number; left: number; width: number } | null>(null);
const selectedImage = ref<SelectedImageState | null>(null);

const filteredQuickItems = computed(() => {
  const query = quickInsert.value?.query.trim().toLowerCase() ?? "";
  if (!query) return QUICK_INSERT_ITEMS;
  return QUICK_INSERT_ITEMS.filter(
    (item) =>
      item.label.toLowerCase().includes(query) ||
      item.id.includes(query) ||
      item.keywords.some((kw) => kw.includes(query)),
  );
});

function clampLeft(rawLeft: number, halfWidth: number): number {
  const host = shell.value;
  if (!host) return Math.max(8, rawLeft);
  const maxWidth = host.clientWidth;
  return Math.max(halfWidth + 8, Math.min(rawLeft, maxWidth - halfWidth - 8));
}

function clampLeftEdge(rawLeft: number, width: number): number {
  const host = shell.value;
  if (!host) return Math.max(8, rawLeft);
  return Math.max(8, Math.min(rawLeft, Math.max(8, host.clientWidth - width - 8)));
}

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

/* ---------- 空行占位提示（含 `/` 快速插入引导，零占位不抖动） ---------- */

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
          return null;
        },
      },
    }),
);

/* ---------- 任务列表复选框（高清晰度自定义 SVG 勾选框） ---------- */

const CHECK_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.4l2.8 2.8 6.2-6.2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';

const taskListItemView = $view(extendListItemSchemaForTask[1], () => {
  return (node: ProseNode, view: EditorView, getPos: () => number | undefined): NodeView => {
    const dom = document.createElement("li");
    const box = document.createElement("button");
    box.type = "button";
    box.className = "sol-task-check";
    box.contentEditable = "false";
    box.setAttribute("role", "checkbox");
    box.innerHTML = CHECK_SVG;

    const content = document.createElement("div");
    content.className = "sol-task-content";
    dom.append(box, content);

    const sync = (target: ProseNode): void => {
      const attrs = target.attrs as Record<string, unknown>;
      const isTask = attrs.checked != null;
      const checked = Boolean(attrs.checked);
      dom.dataset.itemType = isTask ? "task" : "";
      dom.dataset.label = String(attrs.label ?? "");
      dom.dataset.listType = String(attrs.listType ?? "");
      dom.dataset.spread = String(attrs.spread ?? false);
      dom.dataset.checked = String(checked);
      box.setAttribute("aria-checked", String(checked));
      box.setAttribute("aria-label", checked ? "标记为未完成" : "标记为已完成");
      box.classList.toggle("is-checked", checked);
      box.style.display = isTask ? "" : "none";
    };
    sync(node);

    box.addEventListener("mousedown", (event) => event.preventDefault());
    box.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      const pos = getPos();
      if (pos == null) return;
      const current = node.attrs.checked == null ? false : Boolean(node.attrs.checked);
      view.dispatch(
        view.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked: !current }),
      );
      view.focus();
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
      stopEvent: (event) => box.contains(event.target as Node),
      ignoreMutation: (mutation) => box.contains(mutation.target),
    };
  };
});

/* ---------- 可折叠代码块 NodeView（折叠 + 首行预览 + 行号 + 语言选择器 + 一键复制） ---------- */

const CHEVRON_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5.5 3.5L10.5 8l-5 4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const COPY_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>';
const COPIED_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.2 8.4l3 3 6.6-6.6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const CARET_DOWN_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 6.5L8 10l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>';

const codeBlockView = $view(codeBlockSchema.node, () => {
  return (node: ProseNode, view: EditorView, getPos: () => number | undefined): NodeView => {
    let currentNode = node;
    let collapsed = false;
    let lastLineCount = -1;
    let pickerOpen = false;
    let pickerIndex = 0;
    let copiedTimer: ReturnType<typeof setTimeout> | undefined;

    const wrap = document.createElement("div");
    wrap.className = "sol-code-block";
    wrap.dataset.collapsed = "false";

    // Header
    const header = document.createElement("div");
    header.className = "sol-code-header";
    header.contentEditable = "false";

    const foldBtn = document.createElement("button");
    foldBtn.type = "button";
    foldBtn.className = "sol-code-fold-btn";
    foldBtn.innerHTML = CHEVRON_SVG;
    foldBtn.setAttribute("aria-expanded", "true");
    foldBtn.setAttribute("aria-label", "折叠代码块");
    foldBtn.title = "折叠代码块";

    const langWrap = document.createElement("div");
    langWrap.className = "sol-code-lang-wrap";

    const langTrigger = document.createElement("button");
    langTrigger.type = "button";
    langTrigger.className = "sol-code-lang-trigger";
    langTrigger.title = "选择代码语言";

    const langText = document.createElement("span");
    const langCaret = document.createElement("span");
    langCaret.className = "sol-code-lang-caret";
    langCaret.innerHTML = CARET_DOWN_SVG;
    langTrigger.append(langText, langCaret);

    const picker = document.createElement("div");
    picker.className = "sol-code-lang-picker";
    picker.hidden = true;

    const pickerInput = document.createElement("input");
    pickerInput.type = "text";
    pickerInput.className = "sol-code-lang-search";
    pickerInput.placeholder = "搜索或输入语言…";
    pickerInput.spellcheck = false;

    const pickerList = document.createElement("div");
    pickerList.className = "sol-code-lang-list";
    picker.append(pickerInput, pickerList);
    langWrap.append(langTrigger, picker);

    const lineMeta = document.createElement("span");
    lineMeta.className = "sol-code-meta";

    const previewSpan = document.createElement("span");
    previewSpan.className = "sol-code-preview";

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "sol-code-copy-btn";
    copyBtn.title = "复制代码";
    copyBtn.setAttribute("aria-label", "复制代码");
    const copyIcon = document.createElement("span");
    copyIcon.className = "sol-code-copy-icon";
    copyIcon.innerHTML = COPY_SVG;
    const copyLabel = document.createElement("span");
    copyLabel.textContent = "复制";
    copyBtn.append(copyIcon, copyLabel);

    header.append(foldBtn, langWrap, lineMeta, previewSpan, copyBtn);

    // Body
    const bodyWrap = document.createElement("div");
    bodyWrap.className = "sol-code-body-wrap";

    const gutter = document.createElement("div");
    gutter.className = "sol-code-gutter";
    gutter.contentEditable = "false";
    gutter.setAttribute("aria-hidden", "true");

    const pre = document.createElement("pre");
    const code = document.createElement("code");
    code.spellcheck = false;
    pre.append(code);
    bodyWrap.append(gutter, pre);
    wrap.append(header, bodyWrap);

    const applyLanguage = (nextLang: string): void => {
      const pos = getPos();
      if (pos == null) return;
      const cleaned = nextLang.trim();
      if (cleaned !== String(currentNode.attrs.language ?? "")) {
        view.dispatch(
          view.state.tr.setNodeMarkup(pos, undefined, {
            ...currentNode.attrs,
            language: cleaned,
          }),
        );
      }
      closePicker();
      view.focus();
    };

    const renderPickerList = (): void => {
      const query = pickerInput.value.trim();
      const options = filterLanguages(query);
      const customMatch =
        query &&
        !options.some(
          (o) =>
            o.id.toLowerCase() === query.toLowerCase() ||
            o.label.toLowerCase() === query.toLowerCase(),
        );
      const items: Array<{ id: string; label: string; hint: string }> = options.map((o) => ({
        id: o.id,
        label: o.label,
        hint: o.id || "plain",
      }));
      if (customMatch) {
        items.push({ id: query, label: `使用 "${query}"`, hint: "自定义" });
      }
      if (pickerIndex >= items.length) pickerIndex = Math.max(0, items.length - 1);

      pickerList.replaceChildren();
      const currentLang = String(currentNode.attrs.language ?? "").toLowerCase();
      items.forEach((item, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "sol-code-lang-option";
        if (idx === pickerIndex) btn.classList.add("is-focused");
        if (item.id.toLowerCase() === currentLang) btn.classList.add("is-selected");
        const nameEl = document.createElement("span");
        nameEl.textContent = item.label;
        const hintEl = document.createElement("span");
        hintEl.className = "sol-code-lang-option-hint";
        hintEl.textContent = item.hint;
        btn.append(nameEl, hintEl);
        btn.addEventListener("mouseenter", () => {
          pickerIndex = idx;
          for (const child of Array.from(pickerList.children)) {
            child.classList.remove("is-focused");
          }
          btn.classList.add("is-focused");
        });
        btn.addEventListener("mousedown", (e) => e.preventDefault());
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          applyLanguage(item.id);
        });
        pickerList.append(btn);
      });
    };

    const closePicker = (): void => {
      if (!pickerOpen) return;
      pickerOpen = false;
      picker.hidden = true;
      langTrigger.setAttribute("aria-expanded", "false");
      if (activeLangPickerCloser === closePicker) activeLangPickerCloser = null;
    };

    const openPicker = (): void => {
      if (pickerOpen) {
        closePicker();
        return;
      }
      activeLangPickerCloser?.();
      pickerOpen = true;
      pickerIndex = 0;
      pickerInput.value = "";
      picker.hidden = false;
      langTrigger.setAttribute("aria-expanded", "true");
      activeLangPickerCloser = closePicker;
      renderPickerList();
      queueMicrotask(() => pickerInput.focus());
    };

    const setCollapsed = (next: boolean): void => {
      if (collapsed === next) return;
      collapsed = next;
      wrap.dataset.collapsed = String(collapsed);
      foldBtn.setAttribute("aria-expanded", String(!collapsed));
      foldBtn.setAttribute("aria-label", collapsed ? "展开代码块" : "折叠代码块");
      foldBtn.title = collapsed ? "展开代码块" : "折叠代码块";
      if (collapsed) {
        closePicker();
      }
      notifyCodeBlockSummary();
    };

    const sync = (target: ProseNode): void => {
      const langValue = String(target.attrs.language ?? "");
      pre.dataset.language = langValue;
      langText.textContent = languageDisplayLabel(langValue);
      const raw = target.textContent;
      const lines = countCodeLines(raw);
      lineMeta.textContent = `${lines} 行`;
      previewSpan.textContent = collapsedCodePreview(raw);
      if (lines !== lastLineCount) {
        lastLineCount = lines;
        let nums = "";
        for (let i = 1; i <= lines; i += 1) {
          nums += i === 1 ? "1" : `\n${i}`;
        }
        gutter.textContent = nums;
      }
    };
    sync(node);

    foldBtn.addEventListener("mousedown", (e) => e.preventDefault());
    foldBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      setCollapsed(!collapsed);
    });

    // 折叠状态下点击头部空白或预览文本即可快速展开并聚焦代码
    header.addEventListener("click", (e) => {
      if (!collapsed) return;
      const target = e.target as Node;
      if (langWrap.contains(target) || copyBtn.contains(target) || foldBtn.contains(target)) return;
      setCollapsed(false);
      const pos = getPos();
      if (pos != null) {
        const tr = view.state.tr.setSelection(
          TextSelection.near(
            view.state.doc.resolve(Math.min(pos + 1, view.state.doc.content.size)),
          ),
        );
        view.dispatch(tr);
        view.focus();
      }
    });

    langTrigger.addEventListener("mousedown", (e) => e.preventDefault());
    langTrigger.addEventListener("click", (e) => {
      e.stopPropagation();
      openPicker();
    });

    pickerInput.addEventListener("input", () => {
      pickerIndex = 0;
      renderPickerList();
    });
    pickerInput.addEventListener("keydown", (e) => {
      e.stopPropagation();
      const buttons = pickerList.querySelectorAll<HTMLButtonElement>(".sol-code-lang-option");
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (buttons.length) {
          pickerIndex = (pickerIndex + 1) % buttons.length;
          renderPickerList();
          pickerList.children[pickerIndex]?.scrollIntoView({ block: "nearest" });
        }
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        if (buttons.length) {
          pickerIndex = (pickerIndex - 1 + buttons.length) % buttons.length;
          renderPickerList();
          pickerList.children[pickerIndex]?.scrollIntoView({ block: "nearest" });
        }
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        const activeBtn = buttons[pickerIndex];
        if (activeBtn) activeBtn.click();
        else applyLanguage(pickerInput.value);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        closePicker();
        view.focus();
      }
    });

    copyBtn.addEventListener("mousedown", (e) => e.preventDefault());
    copyBtn.addEventListener("click", async (e) => {
      e.stopPropagation();
      const ok = await copyRawText(currentNode.textContent);
      if (!ok) return;
      copyBtn.classList.add("is-copied");
      copyIcon.innerHTML = COPIED_SVG;
      copyLabel.textContent = "已复制";
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => {
        copyBtn.classList.remove("is-copied");
        copyIcon.innerHTML = COPY_SVG;
        copyLabel.textContent = "复制";
      }, 1500);
    });

    const controller: CodeBlockController = {
      getPos,
      getNodeSize: () => currentNode.nodeSize,
      isCollapsed: () => collapsed,
      setCollapsed,
    };
    codeBlockControllers.add(controller);
    notifyCodeBlockSummary();

    return {
      dom: wrap,
      contentDOM: code,
      update: (updated: ProseNode) => {
        if (updated.type.name !== currentNode.type.name) return false;
        const textChanged = updated.textContent !== currentNode.textContent;
        currentNode = updated;
        sync(updated);
        // 若用户在折叠状态下继续输入，自动展开避免盲打
        if (collapsed && textChanged) {
          setCollapsed(false);
        }
        return true;
      },
      destroy: () => {
        clearTimeout(copiedTimer);
        closePicker();
        codeBlockControllers.delete(controller);
        notifyCodeBlockSummary();
      },
      stopEvent: (event) => !pre.contains(event.target as Node),
      ignoreMutation: (mutation) => !code.contains(mutation.target),
    };
  };
});

/* ---------- 零卡顿图片粘贴与拖放插件（落盘为 sol-img:// 本地资源） ---------- */

function insertStoredImages(view: EditorView, sources: string[], atPos?: number): void {
  const imageType = view.state.schema.nodes.image;
  const paragraphType = view.state.schema.nodes.paragraph;
  if (!imageType || !sources.length) return;

  const { state } = view;
  const targetPos = atPos ?? state.selection.from;
  const resolved = state.doc.resolve(Math.min(Math.max(0, targetPos), state.doc.content.size));
  if (resolved.parent.type.name === "code_block") return;

  let tr = state.tr;
  let insertAt = targetPos;
  if (atPos == null && !state.selection.empty) {
    tr = tr.delete(state.selection.from, state.selection.to);
    insertAt = tr.selection.from;
  }

  for (let i = 0; i < sources.length; i += 1) {
    const src = sources[i]!;
    const imgNode = imageType.create({ src, alt: "", title: "" });
    if (i === 0) {
      tr = tr.insert(insertAt, imgNode);
      insertAt += imgNode.nodeSize;
    } else if (paragraphType) {
      const $pos = tr.doc.resolve(Math.min(insertAt, tr.doc.content.size));
      const afterBlock = $pos.depth >= 1 ? $pos.after(1) : tr.doc.content.size;
      const para = paragraphType.create(null, imgNode);
      tr = tr.insert(afterBlock, para);
      insertAt = afterBlock + para.nodeSize;
    }
  }
  view.dispatch(tr.scrollIntoView());
  view.focus();
}

const imageTransferPlugin = $prose(
  () =>
    new Plugin({
      props: {
        handlePaste(view, event) {
          const dt = event.clipboardData;
          if (!dt) return false;
          if (view.state.selection.$from.parent.type.name === "code_block") return false;
          const { files, htmlDataUrls } = extractImagesFromTransfer(dt);
          if (!files.length && !htmlDataUrls.length) return false;

          // 若仅有 HTML 内嵌 base64 且同时存在非空纯文本，尊重常规富文本/纯文本粘贴
          const plain = dt.getData("text/plain").trim();
          if (!files.length && plain.length > 0) return false;

          event.preventDefault();
          void (async () => {
            const stored: string[] = [];
            for (const file of files) {
              try {
                const res = await storeImageBlob(file);
                stored.push(res.src);
              } catch {
                // 单张失败不阻断其余图片
              }
            }
            if (!stored.length) {
              for (const dataUrl of htmlDataUrls) {
                try {
                  const res = await storeImageDataUrl(dataUrl);
                  if (res) stored.push(res.src);
                } catch {
                  // 忽略损坏的 data URI
                }
              }
            }
            if (stored.length && editor.value) {
              editor.value.action((ctx) => {
                insertStoredImages(ctx.get(editorViewCtx), stored);
              });
              flush();
            }
          })();
          return true;
        },

        handleDrop(view, event) {
          const dt = event.dataTransfer;
          if (!dt) return false;
          const { files } = extractImagesFromTransfer(dt);
          if (!files.length) return false;
          event.preventDefault();
          const coords = view.posAtCoords({ left: event.clientX, top: event.clientY });
          const dropPos = coords?.pos;
          void (async () => {
            const stored: string[] = [];
            for (const file of files) {
              try {
                const res = await storeImageBlob(file);
                stored.push(res.src);
              } catch {
                // 忽略单张失败
              }
            }
            if (stored.length && editor.value) {
              editor.value.action((ctx) => {
                insertStoredImages(ctx.get(editorViewCtx), stored, dropPos);
              });
              flush();
            }
          })();
          return true;
        },
      },
    }),
);

/* ---------- 富交互图片 NodeView（8 向缩放 / 拖拽移动位置 / 交互式裁剪 / 旋转 / 描述 / 对齐 / 样式 / 全文同步） ---------- */

const RESIZE_HANDLES = ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as const;
type ResizeHandleKind = (typeof RESIZE_HANDLES)[number];

function deselectActiveImage(): void {
  if (activeImageController) {
    activeImageController.deselect();
    activeImageController = null;
  }
  selectedImage.value = null;
}

function editorContentMaxWidth(): number {
  const editorEl = container.value?.querySelector<HTMLElement>(".ProseMirror");
  if (!editorEl) return 760;
  const style = getComputedStyle(editorEl);
  const padX = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
  return Math.max(240, Math.floor(editorEl.clientWidth - padX));
}

const imageNodeView = $view(imageSchema.node, () => {
  return (node: ProseNode, view: EditorView, getPos: () => number | undefined): NodeView => {
    let currentNode = node;
    let isSelected = false;
    let isCropping = false;
    let currentDisplayUrl = "";
    let lastBoundSrc = "";
    let loadSeq = 0;
    let cropRect: ImageCropRect = { x: 0, y: 0, w: 1, h: 1 };

    const wrap = document.createElement("span");
    wrap.className = "sol-image-node";
    wrap.contentEditable = "false";
    wrap.dataset.selected = "false";
    wrap.dataset.cropping = "false";

    const box = document.createElement("span");
    box.className = "sol-img-box";

    const stage = document.createElement("span");
    stage.className = "sol-img-stage";

    const img = document.createElement("img");
    img.className = "sol-img-el";
    img.draggable = false;
    img.loading = "lazy";

    const missingCard = document.createElement("span");
    missingCard.className = "sol-image-missing";
    missingCard.hidden = true;

    const sizeBadge = document.createElement("span");
    sizeBadge.className = "sol-img-size-badge";
    sizeBadge.hidden = true;

    const handleEls: HTMLElement[] = [];
    for (const dir of RESIZE_HANDLES) {
      const h = document.createElement("span");
      h.className = `sol-img-handle is-${dir}`;
      h.dataset.handle = dir;
      handleEls.push(h);
    }

    // 交互式裁剪覆盖层
    const cropLayer = document.createElement("span");
    cropLayer.className = "sol-img-crop-layer";
    cropLayer.hidden = true;

    const cropBox = document.createElement("span");
    cropBox.className = "sol-img-crop-box";

    const cropGrid = document.createElement("span");
    cropGrid.className = "sol-img-crop-grid";
    cropBox.append(cropGrid);

    for (const dir of RESIZE_HANDLES) {
      const ch = document.createElement("span");
      ch.className = `sol-img-crop-handle is-${dir}`;
      ch.dataset.cropHandle = dir;
      cropBox.append(ch);
    }

    const cropActions = document.createElement("span");
    cropActions.className = "sol-img-crop-actions";
    const cropResetBtn = document.createElement("button");
    cropResetBtn.type = "button";
    cropResetBtn.className = "sol-img-crop-btn";
    cropResetBtn.textContent = "重置";
    const cropCancelBtn = document.createElement("button");
    cropCancelBtn.type = "button";
    cropCancelBtn.className = "sol-img-crop-btn";
    cropCancelBtn.textContent = "取消";
    const cropApplyBtn = document.createElement("button");
    cropApplyBtn.type = "button";
    cropApplyBtn.className = "sol-img-crop-btn is-primary";
    cropApplyBtn.textContent = "应用裁剪";
    cropActions.append(cropResetBtn, cropCancelBtn, cropApplyBtn);

    cropLayer.append(cropBox, cropActions);
    stage.append(img, missingCard, sizeBadge, ...handleEls, cropLayer);

    // 图片下方内联描述输入框
    const captionWrap = document.createElement("span");
    captionWrap.className = "sol-img-caption-wrap";
    captionWrap.hidden = true;
    const captionInput = document.createElement("input");
    captionInput.type = "text";
    captionInput.className = "sol-img-caption-input";
    captionInput.placeholder = "输入图片描述…";
    captionWrap.append(captionInput);

    box.append(stage, captionWrap);
    wrap.append(box);

    const syncCropBoxDom = (): void => {
      cropBox.style.left = `${(cropRect.x * 100).toFixed(3)}%`;
      cropBox.style.top = `${(cropRect.y * 100).toFixed(3)}%`;
      cropBox.style.width = `${(cropRect.w * 100).toFixed(3)}%`;
      cropBox.style.height = `${(cropRect.h * 100).toFixed(3)}%`;
    };

    const getRenderedSize = () => {
      const rect = stage.getBoundingClientRect();
      return {
        width: Math.round(rect.width || img.naturalWidth || 320),
        height: Math.round(rect.height || img.naturalHeight || 200),
        naturalWidth: img.naturalWidth || Math.round(rect.width || 320),
        naturalHeight: img.naturalHeight || Math.round(rect.height || 200),
      };
    };

    const refreshToolbar = (): void => {
      if (!isSelected) return;
      const pos = getPos();
      const host = shell.value;
      if (pos == null || !host) return;
      const hostRect = host.getBoundingClientRect();
      const stageRect = stage.getBoundingClientRect();
      const meta = parseImageMeta(String(currentNode.attrs.title ?? ""));
      const alt = String(currentNode.attrs.alt ?? "");
      const src = String(currentNode.attrs.src ?? "");
      const dims = getRenderedSize();
      const spaceAbove = stageRect.top - hostRect.top;
      const top =
        spaceAbove >= 48 ? stageRect.top - hostRect.top - 44 : stageRect.bottom - hostRect.top + 8;
      selectedImage.value = {
        top: Math.max(6, top),
        left: clampLeft((stageRect.left + stageRect.right) / 2 - hostRect.left, 232),
        pos,
        src,
        isLocalAsset: isSolImageRef(src),
        width: meta.width ?? dims.width,
        height: meta.height ?? dims.height,
        naturalWidth: dims.naturalWidth,
        naturalHeight: dims.naturalHeight,
        maxWidth: editorContentMaxWidth(),
        align: meta.align ?? "left",
        styleKind: meta.style ?? "none",
        link: meta.link ?? "",
        hasCaption: Boolean(meta.showCaption || alt),
        cropping: isCropping,
      };
    };

    const setCropping = (next: boolean): void => {
      if (isCropping === next) return;
      isCropping = next;
      wrap.dataset.cropping = String(next);
      cropLayer.hidden = !next;
      if (next) {
        const meta = parseImageMeta(String(currentNode.attrs.title ?? ""));
        cropRect = meta.crop ? { ...meta.crop } : { x: 0, y: 0, w: 1, h: 1 };
        syncCropBoxDom();
      }
      refreshToolbar();
    };

    const controller: ImageNodeController = {
      getPos,
      deselect: () => {
        isSelected = false;
        isCropping = false;
        wrap.dataset.selected = "false";
        wrap.dataset.cropping = "false";
        cropLayer.hidden = true;
      },
      setCropping,
      isCropping: () => isCropping,
      focusCaption: () => {
        captionWrap.hidden = false;
        queueMicrotask(() => {
          captionInput.focus();
          captionInput.select();
        });
      },
      getDisplayUrl: () => currentDisplayUrl,
      getRenderedSize,
      refreshToolbar,
    };

    const selectThis = (): void => {
      if (activeImageController && activeImageController !== controller) {
        activeImageController.deselect();
      }
      isSelected = true;
      activeImageController = controller;
      wrap.dataset.selected = "true";
      formatBar.value = null;
      quickInsert.value = null;
      linkPopover.value = null;
      // 保持编辑器 DOM 焦点（不滚动），确保 macOS 原生 Edit->Undo / keydown 始终直达 ProseMirror
      view.dom.focus({ preventScroll: true });
      refreshToolbar();
    };

    const syncSrc = (src: string, alt: string): void => {
      if (src === lastBoundSrc) return;
      lastBoundSrc = src;
      const mySeq = ++loadSeq;
      const syncUrl = getCachedImageDisplayUrl(src);
      if (syncUrl) {
        currentDisplayUrl = syncUrl;
        img.src = syncUrl;
        img.hidden = false;
        missingCard.hidden = true;
        return;
      }
      if (isSolImageRef(src)) {
        currentDisplayUrl = "";
        img.hidden = true;
        missingCard.hidden = false;
        missingCard.textContent = "图片加载中…";
        void resolveImageDisplayUrl(src).then((resolved) => {
          if (mySeq !== loadSeq) return;
          if (resolved) {
            currentDisplayUrl = resolved;
            img.src = resolved;
            img.hidden = false;
            missingCard.hidden = true;
            if (isSelected) refreshToolbar();
          } else {
            missingCard.hidden = false;
            missingCard.textContent = alt ? `图片不可用：${alt}` : "本地图片未找到";
          }
        });
        return;
      }
      currentDisplayUrl = "";
      img.hidden = true;
      missingCard.hidden = false;
      missingCard.title = src;
      missingCard.textContent = alt ? `图片：${alt}` : src || "图片（点击设置地址）";
    };

    const syncLayout = (target: ProseNode): void => {
      const src = String(target.attrs.src ?? "");
      const alt = String(target.attrs.alt ?? "");
      const meta = parseImageMeta(String(target.attrs.title ?? ""));

      img.alt = alt;
      wrap.dataset.align = meta.align ?? "left";
      wrap.dataset.style = meta.style ?? "none";

      // 判断是否为独占一行的块级图片，使对齐在整栏宽度下生效
      const pos = getPos();
      let isStandalone = true;
      if (pos != null && pos >= 0 && pos <= view.state.doc.content.size) {
        try {
          const parent = view.state.doc.resolve(pos).parent;
          isStandalone = parent.childCount === 1;
        } catch {
          isStandalone = true;
        }
      }
      wrap.classList.toggle(
        "is-block",
        isStandalone || Boolean(meta.align) || Boolean(meta.showCaption),
      );

      stage.style.width = meta.width ? `${meta.width}px` : "";
      stage.style.height = meta.height ? `${meta.height}px` : "";
      stage.dataset.hasHeight = meta.height ? "true" : "false";
      img.style.transform = meta.rotate ? `rotate(${meta.rotate}deg)` : "";
      if (meta.crop) {
        const top = (meta.crop.y * 100).toFixed(2);
        const right = ((1 - meta.crop.x - meta.crop.w) * 100).toFixed(2);
        const bottom = ((1 - meta.crop.y - meta.crop.h) * 100).toFixed(2);
        const left = (meta.crop.x * 100).toFixed(2);
        img.style.clipPath = `inset(${top}% ${right}% ${bottom}% ${left}%)`;
      } else {
        img.style.clipPath = "";
      }

      if (document.activeElement !== captionInput) {
        captionInput.value = alt;
      }
      captionWrap.hidden = !(
        meta.showCaption ||
        (alt.length > 0 && meta.showCaption !== false && document.activeElement === captionInput)
      );
      syncSrc(src, alt);
      if (isSelected) {
        requestAnimationFrame(() => refreshToolbar());
      }
    };

    img.addEventListener("load", () => {
      if (isSelected) refreshToolbar();
    });
    img.addEventListener("error", () => {
      if (!lastBoundSrc) return;
      img.hidden = true;
      missingCard.hidden = false;
      const alt = String(currentNode.attrs.alt ?? "");
      missingCard.textContent = alt ? `图片加载失败：${alt}` : `图片加载失败：${lastBoundSrc}`;
    });

    // 描述输入框交互
    let skipNextCaptionBlur = false;
    const commitCaption = (): void => {
      const pos = getPos();
      if (pos == null) return;
      const nodeAt = view.state.doc.nodeAt(pos);
      if (!nodeAt || nodeAt.type.name !== "image") return;
      const nextAlt = captionInput.value.trim();
      const meta = parseImageMeta(String(nodeAt.attrs.title ?? ""));
      const nextShowCaption = nextAlt.length > 0;
      if (
        nextAlt === String(nodeAt.attrs.alt ?? "") &&
        Boolean(meta.showCaption) === nextShowCaption
      ) {
        captionWrap.hidden = !nextShowCaption;
        return;
      }
      const nextTitle = mergeImageMeta(String(nodeAt.attrs.title ?? ""), {
        showCaption: nextShowCaption || undefined,
      });
      view.dispatch(
        view.state.tr.setNodeMarkup(pos, undefined, {
          ...nodeAt.attrs,
          alt: nextAlt,
          title: nextTitle,
        }),
      );
      flush();
    };

    captionInput.addEventListener("mousedown", (e) => e.stopPropagation());
    captionInput.addEventListener("click", (e) => e.stopPropagation());
    captionInput.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Enter") {
        e.preventDefault();
        skipNextCaptionBlur = true;
        commitCaption();
        captionInput.blur();
        view.dom.focus({ preventScroll: true });
      } else if (e.key === "Escape") {
        e.preventDefault();
        skipNextCaptionBlur = true;
        const originalAlt = String(currentNode.attrs.alt ?? "");
        captionInput.value = originalAlt;
        const meta = parseImageMeta(String(currentNode.attrs.title ?? ""));
        captionWrap.hidden = !(meta.showCaption || originalAlt.length > 0);
        captionInput.blur();
        view.dom.focus({ preventScroll: true });
      }
    });
    captionInput.addEventListener("blur", () => {
      if (skipNextCaptionBlur) {
        skipNextCaptionBlur = false;
        return;
      }
      commitCaption();
    });

    // 8 向缩放拖拽
    const startResize = (handle: ResizeHandleKind, event: PointerEvent): void => {
      event.preventDefault();
      event.stopPropagation();
      const startX = event.clientX;
      const startY = event.clientY;
      const rect = stage.getBoundingClientRect();
      const startW = Math.max(36, Math.round(rect.width));
      const startH = Math.max(36, Math.round(rect.height));
      const maxW = editorContentMaxWidth();
      let finalW = startW;
      let finalH: number | undefined;
      let moved = false;
      sizeBadge.hidden = false;
      sizeBadge.textContent = `${startW} × ${startH}`;
      document.body.classList.add("sol-is-resizing-img");

      const onMove = (moveEv: PointerEvent): void => {
        if (!moved && Math.hypot(moveEv.clientX - startX, moveEv.clientY - startY) < 2) return;
        moved = true;
        const res = computeResizedDimensions(
          startW,
          startH,
          handle,
          moveEv.clientX - startX,
          moveEv.clientY - startY,
          maxW,
        );
        finalW = res.width;
        finalH = res.height;
        stage.style.width = `${finalW}px`;
        stage.style.height = finalH ? `${finalH}px` : "";
        const liveRect = stage.getBoundingClientRect();
        sizeBadge.textContent = `${Math.round(liveRect.width)} × ${Math.round(liveRect.height)}`;
        refreshToolbar();
      };

      const onUp = (): void => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onUp);
        document.body.classList.remove("sol-is-resizing-img");
        sizeBadge.hidden = true;
        const pos = getPos();
        if (pos == null) return;
        const nodeAt = view.state.doc.nodeAt(pos);
        if (!nodeAt || nodeAt.type.name !== "image") return;
        if (!moved) {
          syncLayout(nodeAt);
          view.dom.focus({ preventScroll: true });
          return;
        }
        const prevTitle = String(nodeAt.attrs.title ?? "");
        const nextTitle = mergeImageMeta(prevTitle, {
          width: finalW,
          height: finalH,
        });
        if (nextTitle === prevTitle) {
          syncLayout(nodeAt);
          view.dom.focus({ preventScroll: true });
          return;
        }
        view.dispatch(
          view.state.tr.setNodeMarkup(pos, undefined, {
            ...nodeAt.attrs,
            title: nextTitle,
          }),
        );
        view.dom.focus({ preventScroll: true });
        flush();
        requestAnimationFrame(() => refreshToolbar());
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    };

    for (const h of handleEls) {
      h.addEventListener("pointerdown", (e) => {
        const dir = h.dataset.handle as ResizeHandleKind | undefined;
        if (dir) startResize(dir, e);
      });
    }

    // 交互式裁剪拖拽（8 向手柄 + 框内拖动）
    const startCropDrag = (handle: CropHandle, event: PointerEvent): void => {
      event.preventDefault();
      event.stopPropagation();
      const stageRect = stage.getBoundingClientRect();
      if (stageRect.width <= 0 || stageRect.height <= 0) return;
      const startX = event.clientX;
      const startY = event.clientY;
      const initial: ImageCropRect = { ...cropRect };

      const onMove = (moveEv: PointerEvent): void => {
        const dxFrac = (moveEv.clientX - startX) / stageRect.width;
        const dyFrac = (moveEv.clientY - startY) / stageRect.height;
        cropRect = updateCropRect(initial, handle, dxFrac, dyFrac);
        syncCropBoxDom();
      };

      const onUp = (): void => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onUp);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    };

    cropBox.addEventListener("pointerdown", (e) => {
      const target = e.target as HTMLElement | null;
      const dir = target?.dataset.cropHandle as CropHandle | undefined;
      startCropDrag(dir ?? "move", e);
    });

    cropResetBtn.addEventListener("mousedown", (e) => e.preventDefault());
    cropResetBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      cropRect = { x: 0, y: 0, w: 1, h: 1 };
      syncCropBoxDom();
    });

    cropCancelBtn.addEventListener("mousedown", (e) => e.preventDefault());
    cropCancelBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      setCropping(false);
    });

    cropApplyBtn.addEventListener("mousedown", (e) => e.preventDefault());
    cropApplyBtn.addEventListener("click", async (e) => {
      e.stopPropagation();
      const pos = getPos();
      if (pos == null) return;
      const nodeAt = view.state.doc.nodeAt(pos);
      if (!nodeAt || nodeAt.type.name !== "image") return;
      const isFull =
        cropRect.x <= 0.002 && cropRect.y <= 0.002 && cropRect.w >= 0.996 && cropRect.h >= 0.996;
      const meta = parseImageMeta(String(nodeAt.attrs.title ?? ""));
      const currentW = meta.width ?? getRenderedSize().width;

      if (isFull) {
        const prevTitle = String(nodeAt.attrs.title ?? "");
        const nextTitle = mergeImageMeta(prevTitle, { crop: undefined });
        if (nextTitle !== prevTitle) {
          view.dispatch(
            view.state.tr.setNodeMarkup(pos, undefined, { ...nodeAt.attrs, title: nextTitle }),
          );
          flush();
        }
        view.dom.focus({ preventScroll: true });
        setCropping(false);
        return;
      }

      cropApplyBtn.disabled = true;
      cropApplyBtn.textContent = "处理中…";
      try {
        const cropped = currentDisplayUrl
          ? await cropImageToAsset(currentDisplayUrl, cropRect)
          : null;
        const freshPos = getPos();
        if (freshPos == null) return;
        const freshNode = view.state.doc.nodeAt(freshPos);
        if (!freshNode || freshNode.type.name !== "image") return;
        if (cropped) {
          const nextWidth = Math.max(36, Math.round(currentW * cropRect.w));
          const nextTitle = mergeImageMeta(String(freshNode.attrs.title ?? ""), {
            width: nextWidth,
            height: undefined,
            crop: undefined,
          });
          view.dispatch(
            view.state.tr.setNodeMarkup(freshPos, undefined, {
              ...freshNode.attrs,
              src: cropped.src,
              title: nextTitle,
            }),
          );
        } else {
          // 跨域外链图片无缝降级为非破坏性 CSS 裁剪元数据
          const nextTitle = mergeImageMeta(String(freshNode.attrs.title ?? ""), {
            crop: cropRect,
          });
          if (nextTitle !== String(freshNode.attrs.title ?? "")) {
            view.dispatch(
              view.state.tr.setNodeMarkup(freshPos, undefined, {
                ...freshNode.attrs,
                title: nextTitle,
              }),
            );
          }
        }
        view.dom.focus({ preventScroll: true });
        setCropping(false);
        flush();
      } finally {
        cropApplyBtn.disabled = false;
        cropApplyBtn.textContent = "应用裁剪";
      }
    });

    // 点击选中 / 拖拽图片主体调整文档内位置（块级重排）
    stage.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || isCropping) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest(".sol-img-handle, .sol-img-crop-layer")) return;
      e.preventDefault();
      e.stopPropagation();

      // Cmd/Ctrl + 点击且配置了跳转链接时直接打开链接
      const meta = parseImageMeta(String(currentNode.attrs.title ?? ""));
      if ((e.metaKey || e.ctrlKey) && meta.link) {
        emit("open-link", meta.link);
        return;
      }

      const startX = e.clientX;
      const startY = e.clientY;
      const pos = getPos();
      const host = shell.value;
      const blockInfo = pos != null ? findTopLevelBlockAt(view.state.doc, pos) : null;
      const fromIndex = blockInfo?.index ?? -1;
      let dragging = false;
      let dropSlot = fromIndex;

      const onMove = (moveEv: PointerEvent): void => {
        if (fromIndex < 0 || !host) return;
        if (!dragging && Math.hypot(moveEv.clientX - startX, moveEv.clientY - startY) < 8) {
          return;
        }
        if (!dragging) {
          dragging = true;
          deselectActiveImage();
          document.body.classList.add("sol-is-dragging");
        }
        const hostRect = host.getBoundingClientRect();
        const editorEl = container.value?.querySelector<HTMLElement>(".ProseMirror");
        const editorRect = editorEl?.getBoundingClientRect() ?? hostRect;
        const { doc } = view.state;
        let offset = 0;
        let chosenSlot = doc.childCount;
        let chosenY = editorRect.bottom - hostRect.top;
        for (let i = 0; i < doc.childCount; i += 1) {
          const child = doc.child(i);
          const dom = view.nodeDOM(offset);
          if (dom instanceof HTMLElement) {
            const rect = dom.getBoundingClientRect();
            if (moveEv.clientY < rect.top + rect.height / 2) {
              chosenSlot = i;
              chosenY = rect.top - hostRect.top - 2;
              break;
            }
            chosenY = rect.bottom - hostRect.top + 2;
          }
          offset += child.nodeSize;
        }
        dropSlot = chosenSlot;
        dragDropLine.value = {
          top: chosenY,
          left: editorRect.left - hostRect.left,
          width: editorRect.width,
        };
      };

      const onUp = (): void => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onUp);
        document.body.classList.remove("sol-is-dragging");
        dragDropLine.value = null;
        if (dragging && fromIndex >= 0) {
          reorderTopLevelBlock(view, fromIndex, dropSlot);
          flush();
          return;
        }
        selectThis();
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    });

    syncLayout(node);

    return {
      dom: wrap,
      update: (updated: ProseNode) => {
        if (updated.type.name !== currentNode.type.name) return false;
        currentNode = updated;
        syncLayout(updated);
        return true;
      },
      destroy: () => {
        loadSeq += 1;
        if (activeImageController === controller) {
          activeImageController = null;
          selectedImage.value = null;
        }
      },
      stopEvent: () => true,
      ignoreMutation: () => true,
    };
  };
});

/* ---------- 图片工具栏回调（旋转 / 裁剪 / 宽高 / 链接 / 描述 / 对齐 / 样式 / 全文同步 / 删除） ---------- */

function attrsShallowEqual(
  prev: Readonly<Record<string, unknown>>,
  next: Readonly<Record<string, unknown>>,
): boolean {
  const keys = new Set([...Object.keys(prev), ...Object.keys(next)]);
  for (const key of keys) {
    if (prev[key] !== next[key]) return false;
  }
  return true;
}

function updateSelectedImageNode(
  mutator: (node: ProseNode) => Record<string, unknown> | null,
  keepFocus = true,
): void {
  const state = selectedImage.value;
  const instance = editor.value;
  if (!state || !instance) return;
  const pos = activeImageController?.getPos() ?? state.pos;
  let mutated = false;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const node = view.state.doc.nodeAt(pos);
    if (!node || node.type.name !== "image") return;
    const nextAttrs = mutator(node);
    if (!nextAttrs || attrsShallowEqual(node.attrs, nextAttrs)) {
      if (keepFocus) view.dom.focus({ preventScroll: true });
      return;
    }
    view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, nextAttrs));
    mutated = true;
    if (keepFocus) view.dom.focus({ preventScroll: true });
  });
  if (mutated) flush();
  requestAnimationFrame(() => activeImageController?.refreshToolbar());
}

async function onImageRotate(): Promise<void> {
  const state = selectedImage.value;
  const ctrl = activeImageController;
  if (!state || !ctrl) return;
  const displayUrl = ctrl.getDisplayUrl();
  const rotated = displayUrl ? await rotateImageToAsset(displayUrl) : null;
  if (rotated) {
    updateSelectedImageNode((node) => {
      const meta = parseImageMeta(String(node.attrs.title ?? ""));
      const nextWidth =
        meta.height ??
        (meta.width
          ? Math.round(meta.width * (rotated.width / Math.max(1, rotated.height)))
          : undefined);
      const nextTitle = mergeImageMeta(String(node.attrs.title ?? ""), {
        width: nextWidth ? Math.min(nextWidth, editorContentMaxWidth()) : undefined,
        height: undefined,
        rotate: undefined,
        crop: undefined,
      });
      return { ...node.attrs, src: rotated.src, title: nextTitle };
    });
    return;
  }
  updateSelectedImageNode((node) => {
    const meta = parseImageMeta(String(node.attrs.title ?? ""));
    const nextRot = (((meta.rotate ?? 0) + 90) % 360) as ImageRotation;
    const nextTitle = mergeImageMeta(String(node.attrs.title ?? ""), {
      rotate: nextRot === 0 ? undefined : nextRot,
    });
    return { ...node.attrs, title: nextTitle };
  });
}

function onImageToggleCrop(): void {
  if (!activeImageController) return;
  activeImageController.setCropping(!activeImageController.isCropping());
}

function onImageResize(payload: { width: number; height?: number }): void {
  updateSelectedImageNode((node) => ({
    ...node.attrs,
    title: mergeImageMeta(String(node.attrs.title ?? ""), {
      width: payload.width,
      height: payload.height,
    }),
  }));
}

function onImageUpdateLink(payload: { src: string; link: string }): void {
  updateSelectedImageNode((node) => ({
    ...node.attrs,
    src: payload.src || node.attrs.src,
    title: mergeImageMeta(String(node.attrs.title ?? ""), {
      link: payload.link || undefined,
    }),
  }));
}

function onImageToggleCaption(): void {
  const ctrl = activeImageController;
  if (!ctrl) return;
  // 仅展开并聚焦描述输入框，不提前派发文档事务；待用户实际提交非空描述时再写入单步历史
  ctrl.focusCaption();
}

function restoreEditorFocus(): void {
  const instance = editor.value;
  if (!instance) return;
  instance.action((ctx) => {
    ctx.get(editorViewCtx).dom.focus({ preventScroll: true });
  });
}

function onImageSetAlign(align: ImageAlign): void {
  updateSelectedImageNode((node) => ({
    ...node.attrs,
    title: mergeImageMeta(String(node.attrs.title ?? ""), {
      align: align === "left" ? undefined : align,
    }),
  }));
}

function onImageSetStyle(style: ImageStyle): void {
  updateSelectedImageNode((node) => ({
    ...node.attrs,
    title: mergeImageMeta(String(node.attrs.title ?? ""), {
      style: style === "none" ? undefined : style,
    }),
  }));
}

function onImageSyncAll(mode: "style" | "width"): void {
  const state = selectedImage.value;
  const instance = editor.value;
  if (!state || !instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const tr = view.state.tr;
    let changed = false;
    view.state.doc.descendants((node, pos) => {
      if (node.type.name !== "image") return true;
      const patch =
        mode === "style"
          ? {
              style: state.styleKind === "none" ? undefined : state.styleKind,
              align: state.align === "left" ? undefined : state.align,
            }
          : {
              width: state.width,
              height: undefined,
            };
      const nextTitle = mergeImageMeta(String(node.attrs.title ?? ""), patch);
      if (nextTitle !== String(node.attrs.title ?? "")) {
        tr.setNodeMarkup(pos, undefined, { ...node.attrs, title: nextTitle });
        changed = true;
      }
      return false;
    });
    if (changed) {
      view.dispatch(tr);
      view.dom.focus({ preventScroll: true });
    }
  });
  flush();
  void sol.ui
    .toast({
      message: mode === "style" ? "已同步图片样式到全文" : "已同步图片宽度到全文",
      tone: "success",
    })
    .catch(() => {});
  requestAnimationFrame(() => activeImageController?.refreshToolbar());
}

function removeSelectedImage(): void {
  const state = selectedImage.value;
  const instance = editor.value;
  if (!state || !instance) return;
  const pos = activeImageController?.getPos() ?? state.pos;
  deselectActiveImage();
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const node = view.state.doc.nodeAt(pos);
    if (!node || node.type.name !== "image") return;
    view.dispatch(view.state.tr.delete(pos, pos + node.nodeSize));
    view.dom.focus({ preventScroll: true });
  });
  flush();
}

/* ---------- 实时代码词法高亮装饰器 ---------- */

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

/* ---------- MarkText 实时交互插件（活动块、行内语法显露、快速插入、格式条、链接卡、表格条、打字机居中） ---------- */

const liveInteractionKey = new PluginKey("sol-marktext-live");

function syncOverlays(view: EditorView): void {
  syncTableToolbar(view);
  syncFormatToolbar(view);
  syncQuickInsert(view);
  syncLinkPopover(view);
  syncActiveBlockHandle(view);
  if (props.typewriterMode && view.hasFocus()) {
    scheduleTypewriterScroll(view);
  }
}

function scheduleTypewriterScroll(view: EditorView): void {
  cancelAnimationFrame(typewriterRaf);
  typewriterRaf = requestAnimationFrame(() => {
    const host = shell.value;
    if (!host || !view.hasFocus()) return;
    const viewport = host.closest<HTMLElement>('[data-slot="scroll-area-viewport"]');
    if (!viewport) return;
    try {
      const coords = view.coordsAtPos(view.state.selection.head);
      const vpRect = viewport.getBoundingClientRect();
      const desiredY = vpRect.top + vpRect.height * 0.44;
      const delta = coords.top - desiredY;
      if (Math.abs(delta) > 28) {
        viewport.scrollTop += delta;
      }
    } catch {
      // 坐标不可用时跳过
    }
  });
}

function syncFormatToolbar(view: EditorView): void {
  const host = shell.value;
  const { state } = view;
  const { selection } = state;
  if (
    !host ||
    isMouseSelecting ||
    selection.empty ||
    !(selection instanceof TextSelection) ||
    selection.$from.parent.type.name === "code_block" ||
    quickInsert.value
  ) {
    formatBar.value = null;
    return;
  }

  const hostRect = host.getBoundingClientRect();
  try {
    const startCoords = view.coordsAtPos(selection.from);
    const endCoords = view.coordsAtPos(selection.to);
    const topCoord = Math.min(startCoords.top, endCoords.top);
    const midX = (startCoords.left + endCoords.right) / 2;
    const topInHost = topCoord - hostRect.top;
    const { marks } = state.schema;
    const hasMark = (name: string): boolean => {
      const m = marks[name];
      if (!m) return false;
      return state.doc.rangeHasMark(selection.from, selection.to, m);
    };
    formatBar.value = {
      top:
        topInHost >= 46
          ? topInHost - 40
          : Math.max(startCoords.bottom, endCoords.bottom) - hostRect.top + 8,
      left: clampLeft(midX - hostRect.left, 118),
      active: {
        bold: hasMark("strong"),
        italic: hasMark("emphasis"),
        strike: hasMark("strike_through"),
        code: hasMark("inlineCode"),
        link: hasMark("link"),
      },
    };
  } catch {
    formatBar.value = null;
  }
}

function syncQuickInsert(view: EditorView): void {
  const host = shell.value;
  const { selection } = view.state;
  if (!host || !(selection instanceof TextSelection) || !selection.$cursor) {
    quickInsert.value = null;
    return;
  }
  const caret = selection.$cursor;
  const trigger = extractSlashTrigger(caret.parent, caret.pos, caret.start());
  if (!trigger) {
    quickInsert.value = null;
    return;
  }
  try {
    const hostRect = host.getBoundingClientRect();
    const coords = view.coordsAtPos(trigger.from);
    const viewport = host.closest<HTMLElement>('[data-slot="scroll-area-viewport"]');
    const vpBottom = viewport ? viewport.getBoundingClientRect().bottom : window.innerHeight;
    const spaceBelow = vpBottom - coords.bottom;
    const estimatedHeight = 310;
    const rawTop =
      spaceBelow < estimatedHeight && coords.top - hostRect.top > estimatedHeight
        ? coords.top - hostRect.top - estimatedHeight - 6
        : coords.bottom - hostRect.top + 6;
    const prevQuery = quickInsert.value?.query ?? null;
    quickInsert.value = {
      top: Math.max(8, rawTop),
      left: clampLeftEdge(coords.left - hostRect.left, 236),
      from: trigger.from,
      to: trigger.to,
      hardbreakBeforePos: trigger.hardbreakBeforePos,
      query: trigger.query,
      activeIndex: prevQuery === trigger.query ? (quickInsert.value?.activeIndex ?? 0) : 0,
    };
  } catch {
    quickInsert.value = null;
  }
}

function openLinkEditorAt(view: EditorView, from: number, to: number): void {
  const host = shell.value;
  if (!host) return;
  const linkType = view.state.schema.marks.link;
  if (!linkType) return;
  const label = view.state.doc.textBetween(from, to);
  let href = "";
  view.state.doc.nodesBetween(from, to, (node) => {
    const found = node.marks.find((m) => m.type === linkType);
    if (found && !href) href = String(found.attrs.href ?? "");
  });
  try {
    const hostRect = host.getBoundingClientRect();
    const startCoords = view.coordsAtPos(from);
    const endCoords = view.coordsAtPos(to);
    linkPopover.value = {
      top: Math.max(startCoords.bottom, endCoords.bottom) - hostRect.top + 8,
      left: clampLeft((startCoords.left + endCoords.right) / 2 - hostRect.left, 145),
      from,
      to,
      label,
      href,
      editing: true,
    };
  } catch {
    // 坐标无效时忽略
  }
}

function syncLinkPopover(view: EditorView): void {
  // 若正在编辑链接弹窗内，不自动关闭
  if (linkPopover.value?.editing) return;
  const host = shell.value;
  const { selection } = view.state;
  if (!host || !(selection instanceof TextSelection) || !selection.$cursor) {
    linkPopover.value = null;
    return;
  }
  const caret = selection.$cursor;
  const linkType = view.state.schema.marks.link;
  if (!linkType) {
    linkPopover.value = null;
    return;
  }
  const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
  const linkSpan = active?.spans.find((s) => s.mark.type === linkType);
  if (!linkSpan) {
    linkPopover.value = null;
    return;
  }
  try {
    const hostRect = host.getBoundingClientRect();
    const startCoords = view.coordsAtPos(linkSpan.from);
    const endCoords = view.coordsAtPos(linkSpan.to);
    linkPopover.value = {
      top: Math.max(startCoords.bottom, endCoords.bottom) - hostRect.top + 6,
      left: clampLeft((startCoords.left + endCoords.right) / 2 - hostRect.left, 140),
      from: linkSpan.from,
      to: linkSpan.to,
      label: view.state.doc.textBetween(linkSpan.from, linkSpan.to),
      href: String(linkSpan.mark.attrs.href ?? ""),
      editing: false,
    };
  } catch {
    linkPopover.value = null;
  }
}

function blockBadgeFor(node: ProseNode): string {
  if (node.type.name === "heading") {
    return `H${Math.max(1, Math.min(6, Number(node.attrs.level ?? 1)))}`;
  }
  return "";
}

function computeBlockHandleForPos(
  view: EditorView,
  blockPos: number,
  blockIndex: number,
  node: ProseNode,
): BlockHandleState | null {
  const host = shell.value;
  if (!host) return null;
  const dom = view.nodeDOM(blockPos);
  const el = dom instanceof HTMLElement ? dom : null;
  if (!el) return null;
  const hostRect = host.getBoundingClientRect();
  const elRect = el.getBoundingClientRect();
  const style = getComputedStyle(el);
  const lineHeight = Number.parseFloat(style.lineHeight) || 24;
  const padTop = Number.parseFloat(style.paddingTop) || 0;
  const topOffset =
    node.type.name === "code_block" || node.type.name === "table"
      ? 6
      : Math.max(0, padTop + (lineHeight - 22) / 2);

  return {
    top: elRect.top - hostRect.top + topOffset,
    left: Math.max(2, elRect.left - hostRect.left - 44),
    blockPos,
    blockIndex,
    badge: blockBadgeFor(node),
    canMoveUp: blockIndex > 0,
    canMoveDown: blockIndex < view.state.doc.childCount - 1,
  };
}

function syncActiveBlockHandle(view: EditorView): void {
  if (blockMenuOpen.value) return;
  const info = findTopLevelBlockAt(view.state.doc, view.state.selection.from);
  if (!info) {
    blockHandle.value = null;
    return;
  }
  blockHandle.value = computeBlockHandleForPos(view, info.pos, info.index, info.node);
}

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
  const $from = view.state.selection.$from;
  let alignment: "left" | "center" | "right" | null = null;
  for (let d = $from.depth; d > 0; d -= 1) {
    const n = $from.node(d);
    if (n.type.name === "table_cell" || n.type.name === "table_header") {
      const raw = n.attrs.alignment;
      if (raw === "left" || raw === "center" || raw === "right") alignment = raw;
      break;
    }
  }
  const hostRect = host.getBoundingClientRect();
  const tableRect = tableEl.getBoundingClientRect();
  const spaceAbove = tableRect.top - hostRect.top;
  tableBar.value = {
    top: spaceAbove >= 36 ? spaceAbove - 32 : tableRect.bottom - hostRect.top + 6,
    left: clampLeft((tableRect.left + tableRect.right) / 2 - hostRect.left, 180),
    alignment,
  };
}

const markTextLivePlugin = $prose(
  () =>
    new Plugin({
      key: liveInteractionKey,
      view() {
        return {
          update(view) {
            syncOverlays(view);
          },
          destroy() {
            quickInsert.value = null;
            formatBar.value = null;
            linkPopover.value = null;
            tableBar.value = null;
            blockHandle.value = null;
            blockMenuOpen.value = false;
            deselectActiveImage();
          },
        };
      },
      props: {
        handleKeyDown(view, event) {
          // 1. `/` 快速插入面板键盘拦截
          if (quickInsert.value) {
            const items = filteredQuickItems.value;
            if (event.key === "ArrowDown") {
              event.preventDefault();
              if (items.length) {
                quickInsert.value = {
                  ...quickInsert.value,
                  activeIndex: (quickInsert.value.activeIndex + 1) % items.length,
                };
              }
              return true;
            }
            if (event.key === "ArrowUp") {
              event.preventDefault();
              if (items.length) {
                quickInsert.value = {
                  ...quickInsert.value,
                  activeIndex: (quickInsert.value.activeIndex - 1 + items.length) % items.length,
                };
              }
              return true;
            }
            if (event.key === "Enter" || event.key === "Tab") {
              const target = items[quickInsert.value.activeIndex];
              if (target) {
                event.preventDefault();
                applyQuickInsert(target.id);
                return true;
              }
            }
            if (event.key === "Escape") {
              event.preventDefault();
              quickInsert.value = null;
              return true;
            }
          }
          // 2. 选中图片时的键盘操作：Backspace/Delete 删除选中图片，Escape 取消裁剪/选中；
          //    按下 Cmd/Ctrl 组合键（如撤回/重做）保留选中态以便连续观察效果。
          if (selectedImage.value) {
            if (
              (event.key === "Backspace" || event.key === "Delete") &&
              !activeImageController?.isCropping()
            ) {
              event.preventDefault();
              removeSelectedImage();
              return true;
            }
            if (event.key === "Escape") {
              event.preventDefault();
              if (activeImageController?.isCropping()) {
                activeImageController.setCropping(false);
              } else {
                deselectActiveImage();
              }
              return true;
            }
            if (
              !event.metaKey &&
              !event.ctrlKey &&
              !event.altKey &&
              (event.key.length === 1 || event.key.startsWith("Arrow") || event.key === "Enter")
            ) {
              deselectActiveImage();
            }
          }
          // 3. 其他浮层按下 Escape 先关闭浮层，不失焦
          if (event.key === "Escape" && dismissOverlays()) {
            event.preventDefault();
            return true;
          }
          void view;
          return false;
        },

        decorations(state) {
          const decorations: Decoration[] = [];
          const { selection } = state;

          // 1. 标记当前活动顶层块（专注模式弱化其余块 + 标题左栏指示）
          const activeBlock = findTopLevelBlockAt(state.doc, selection.from);
          if (activeBlock) {
            decorations.push(
              Decoration.node(activeBlock.pos, activeBlock.pos + activeBlock.node.nodeSize, {
                class: "sol-block-active",
              }),
            );
          }

          // 2. 光标落入行内格式（粗体 / 斜体 / 删除线 / 行内代码）时展开轻量化语法标记；点击标记直接清除该格式
          const caret = selection instanceof TextSelection && selection.$cursor;
          if (caret && caret.parent.isTextblock) {
            const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
            if (active) {
              active.spans.forEach((span, index) => {
                // 链接使用独立悬浮编辑卡（LinkPopover），不插入冗长 URL 文本破坏行排版
                if (span.mark.type.name === "link") return;
                const openWidget = Decoration.widget(
                  span.from,
                  (view) => {
                    const el = document.createElement("span");
                    el.className = "sol-inline-marker";
                    el.textContent = span.open;
                    el.title = "点击移除格式";
                    el.addEventListener("mousedown", (e) => e.preventDefault());
                    el.addEventListener("click", (e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      view.dispatch(
                        view.state.tr
                          .removeMark(span.from, span.to, span.mark.type)
                          .setStoredMarks([]),
                      );
                      view.focus();
                    });
                    return el;
                  },
                  {
                    side: -10 + index,
                    marks: [],
                    key: `m-open-${span.mark.type.name}-${span.from}-${span.to}`,
                    stopEvent: (e) => e.type === "mousedown" || e.type === "click",
                  },
                );
                const closeWidget = Decoration.widget(
                  span.to,
                  (view) => {
                    const el = document.createElement("span");
                    el.className = "sol-inline-marker";
                    el.textContent = span.close;
                    el.title = "点击移除格式";
                    el.addEventListener("mousedown", (e) => e.preventDefault());
                    el.addEventListener("click", (e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      view.dispatch(
                        view.state.tr
                          .removeMark(span.from, span.to, span.mark.type)
                          .setStoredMarks([]),
                      );
                      view.focus();
                    });
                    return el;
                  },
                  {
                    side: 10 - index,
                    marks: [],
                    key: `m-close-${span.mark.type.name}-${span.from}-${span.to}`,
                    stopEvent: (e) => e.type === "mousedown" || e.type === "click",
                  },
                );
                decorations.push(openWidget, closeWidget);
              });
            }
          }

          return decorations.length ? DecorationSet.create(state.doc, decorations) : null;
        },
      },
    }),
);

/* ---------- 交互回调执行 ---------- */

function applyQuickInsert(kind: BlockKindTarget): void {
  const current = quickInsert.value;
  const instance = editor.value;
  quickInsert.value = null;
  if (!current || !instance) return;

  let handledAtomically = false;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const { schema } = view.state;
    let tr = view.state.tr.delete(current.from, current.to);
    if (current.hardbreakBeforePos != null) {
      const hbPos = tr.mapping.map(current.hardbreakBeforePos);
      const hbNode = tr.doc.nodeAt(hbPos);
      if (hbNode && hbNode.type.name === "hardbreak") {
        tr = tr.delete(hbPos, hbPos + hbNode.nodeSize).split(hbPos);
      }
    }

    const $pos = tr.selection.$from;
    const blockStart = $pos.depth >= 1 ? $pos.before($pos.depth) : 0;
    const blockEnd = $pos.depth >= 1 ? $pos.after($pos.depth) : tr.doc.content.size;

    const headingLevels: Partial<Record<BlockKindTarget, number>> = {
      h1: 1,
      h2: 2,
      h3: 3,
      h4: 4,
      h5: 5,
      h6: 6,
    };
    const headingLevel = headingLevels[kind];

    if (kind === "paragraph" && schema.nodes.paragraph) {
      tr = tr.setBlockType(blockStart, blockEnd, schema.nodes.paragraph);
      handledAtomically = true;
    } else if (headingLevel != null && schema.nodes.heading) {
      tr = tr.setBlockType(blockStart, blockEnd, schema.nodes.heading, { level: headingLevel });
      handledAtomically = true;
    } else if (kind === "code" && schema.nodes.code_block) {
      tr = tr.setBlockType(blockStart, blockEnd, schema.nodes.code_block, { language: "" });
      handledAtomically = true;
    } else if (kind === "hr" && schema.nodes.hr && schema.nodes.paragraph) {
      const hr = schema.nodes.hr.create();
      const para = schema.nodes.paragraph.create();
      tr = tr.replaceWith(blockStart, blockEnd, [hr, para]);
      const nextPos = Math.min(blockStart + hr.nodeSize + 1, tr.doc.content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(nextPos)));
      handledAtomically = true;
    } else if (kind === "table") {
      const tableNode = buildTableNode(schema, ["", "", ""], 2);
      if (tableNode) {
        tr = tr.replaceWith(blockStart, blockEnd, tableNode);
        const map = TableMap.get(tableNode);
        const firstCellRel = map.map[0] ?? 0;
        const nextPos = Math.min(blockStart + 1 + firstCellRel + 1, tr.doc.content.size);
        tr.setSelection(TextSelection.near(tr.doc.resolve(nextPos)));
        handledAtomically = true;
      }
    }

    if (handledAtomically) {
      view.dispatch(tr.scrollIntoView());
      view.focus();
    } else {
      view.dispatch(tr);
    }
  });

  if (handledAtomically) {
    flush();
    return;
  }

  transform(kind);
  focus();
}

function runFormatAction(kind: InlineFormatAction): void {
  const instance = editor.value;
  if (!instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const { state, dispatch } = view;
    const { marks } = state.schema;
    switch (kind) {
      case "bold":
        if (marks.strong) toggleMark(marks.strong)(state, dispatch);
        break;
      case "italic":
        if (marks.emphasis) toggleMark(marks.emphasis)(state, dispatch);
        break;
      case "strike":
        if (marks.strike_through) toggleMark(marks.strike_through)(state, dispatch);
        break;
      case "code":
        if (marks.inlineCode) toggleMark(marks.inlineCode)(state, dispatch);
        break;
      case "clear":
        clearInlineFormatting()(state, dispatch);
        break;
      case "link": {
        if (!marks.link || state.selection.empty) break;
        const { from, to } = state.selection;
        formatBar.value = null;
        openLinkEditorAt(view, from, to);
        return;
      }
    }
    view.focus();
  });
  flush();
}

function saveLinkPopover(payload: { label: string; href: string }): void {
  const state = linkPopover.value;
  const instance = editor.value;
  if (!state || !instance) return;
  let mutated = false;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const linkType = view.state.schema.marks.link;
    if (!linkType) return;
    const nextHref = payload.href.trim();
    const nextLabel = payload.label.trim() || nextHref || state.label;
    if (!nextLabel && state.from === state.to) {
      view.focus();
      return;
    }
    let tr = view.state.tr;
    if (!nextHref) {
      if (state.from === state.to) {
        tr = tr.insertText(nextLabel, state.from);
      } else {
        tr = tr.replaceWith(
          state.from,
          state.to,
          nextLabel ? view.state.schema.text(nextLabel) : [],
        );
      }
    } else {
      const mark = linkType.create({ href: nextHref });
      const node = view.state.schema.text(nextLabel, [mark]);
      tr =
        state.from === state.to
          ? tr.insert(state.from, node)
          : tr.replaceWith(state.from, state.to, node);
    }
    const endPos = Math.min(state.from + nextLabel.length, tr.doc.content.size);
    tr.setSelection(TextSelection.near(tr.doc.resolve(endPos))).setStoredMarks([]);
    view.dispatch(tr);
    mutated = true;
    view.focus();
  });
  linkPopover.value = null;
  if (mutated) flush();
}

function unlinkPopover(): void {
  const state = linkPopover.value;
  const instance = editor.value;
  if (!state || !instance) return;
  let mutated = false;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const linkType = view.state.schema.marks.link;
    if (!linkType) return;
    if (state.from < state.to && view.state.doc.rangeHasMark(state.from, state.to, linkType)) {
      view.dispatch(view.state.tr.removeMark(state.from, state.to, linkType).setStoredMarks([]));
      mutated = true;
    }
    view.focus();
  });
  linkPopover.value = null;
  if (mutated) flush();
}

function cancelLinkPopover(): void {
  linkPopover.value = null;
  focus();
}

function runTableAction(action: TableToolbarAction): void {
  const instance = editor.value;
  if (!instance) return;
  let mutated = false;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    mutated = execTableStructureAction(view, action);
    view.focus();
  });
  if (mutated) flush();
}

/* ---------- 左侧块手柄：快速插入 / 转换 / 块操作 / 拖拽重排 ---------- */

function onQuickAddFromHandle(): void {
  const handle = blockHandle.value;
  const instance = editor.value;
  blockMenuOpen.value = false;
  if (!handle || !instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const info = findTopLevelBlockAt(view.state.doc, handle.blockPos);
    const paragraphType = view.state.schema.nodes.paragraph;
    if (!info || !paragraphType) return;
    const insertAt = info.pos + info.node.nodeSize;
    const para = paragraphType.create(null, view.state.schema.text("/"));
    const tr = view.state.tr.insert(insertAt, para);
    tr.setSelection(TextSelection.near(tr.doc.resolve(insertAt + 2)));
    view.dispatch(tr.scrollIntoView());
    view.focus();
  });
}

function onTurnIntoFromHandle(kind: BlockKindTarget): void {
  const handle = blockHandle.value;
  const instance = editor.value;
  blockMenuOpen.value = false;
  if (!handle || !instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const targetPos = Math.min(handle.blockPos + 1, view.state.doc.content.size);
    view.dispatch(
      view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(targetPos))),
    );
  });
  transform(kind);
  focus();
}

function onActionFromHandle(action: BlockHandleAction): void {
  const handle = blockHandle.value;
  const instance = editor.value;
  blockMenuOpen.value = false;
  if (!handle || !instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const targetPos = Math.min(handle.blockPos + 1, view.state.doc.content.size);
    view.dispatch(
      view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(targetPos))),
    );
    switch (action) {
      case "insert-before":
        insertParagraphAround(handle.blockPos, "before")(view.state, view.dispatch);
        break;
      case "insert-after":
        insertParagraphAround(handle.blockPos, "after")(view.state, view.dispatch);
        break;
      case "duplicate":
        duplicateBlockAt(handle.blockPos)(view.state, view.dispatch);
        break;
      case "move-up":
        moveTopLevelBlock(-1)(view.state, view.dispatch);
        break;
      case "move-down":
        moveTopLevelBlock(1)(view.state, view.dispatch);
        break;
      case "delete":
        deleteBlockAt(handle.blockPos)(view.state, view.dispatch);
        break;
    }
    view.focus();
  });
  flush();
}

let blockHandleDragged = false;

function onStartBlockDrag(event: PointerEvent): void {
  if (event.button !== 0) return;
  const handle = blockHandle.value;
  const instance = editor.value;
  const host = shell.value;
  if (!handle || !instance || !host) return;

  const fromIndex = handle.blockIndex;
  const startY = event.clientY;
  const startX = event.clientX;
  let dragging = false;
  let dropSlot = fromIndex;
  blockHandleDragged = false;

  const computeDropSlot = (
    clientY: number,
  ): { slot: number; top: number; left: number; width: number } | null => {
    let result: { slot: number; top: number; left: number; width: number } | null = null;
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      const { doc } = view.state;
      const hostRect = host.getBoundingClientRect();
      const editorEl = container.value?.querySelector<HTMLElement>(".ProseMirror");
      const editorRect = editorEl?.getBoundingClientRect() ?? hostRect;
      let offset = 0;
      let chosenSlot = doc.childCount;
      let chosenY = editorRect.bottom - hostRect.top;

      for (let i = 0; i < doc.childCount; i += 1) {
        const child = doc.child(i);
        const dom = view.nodeDOM(offset);
        if (dom instanceof HTMLElement) {
          const rect = dom.getBoundingClientRect();
          const mid = rect.top + rect.height / 2;
          if (clientY < mid) {
            chosenSlot = i;
            chosenY = rect.top - hostRect.top - 2;
            break;
          }
          chosenY = rect.bottom - hostRect.top + 2;
        }
        offset += child.nodeSize;
      }
      result = {
        slot: chosenSlot,
        top: chosenY,
        left: editorRect.left - hostRect.left,
        width: editorRect.width,
      };
    });
    return result;
  };

  const onMove = (moveEvent: PointerEvent): void => {
    if (!dragging && Math.hypot(moveEvent.clientX - startX, moveEvent.clientY - startY) < 6) {
      return;
    }
    if (!dragging) {
      dragging = true;
      blockHandleDragged = true;
      blockMenuOpen.value = false;
      document.body.classList.add("sol-is-dragging");
    }
    const computedDrop = computeDropSlot(moveEvent.clientY);
    if (computedDrop) {
      dropSlot = computedDrop.slot;
      dragDropLine.value = {
        top: computedDrop.top,
        left: computedDrop.left,
        width: computedDrop.width,
      };
    }
  };

  const onUp = (): void => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onUp);
    document.body.classList.remove("sol-is-dragging");
    dragDropLine.value = null;
    if (!dragging) return;
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      reorderTopLevelBlock(view, fromIndex, dropSlot);
    });
    flush();
  };

  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
  window.addEventListener("pointercancel", onUp);
}

function onToggleBlockMenu(): void {
  if (blockHandleDragged) {
    blockHandleDragged = false;
    return;
  }
  blockMenuOpen.value = !blockMenuOpen.value;
}

function onShellMouseMove(event: MouseEvent): void {
  if (blockMenuOpen.value || dragDropLine.value) return;
  const instance = editor.value;
  if (!instance) return;
  const target = event.target as HTMLElement | null;
  if (target?.closest(".sol-block-gutter")) return;

  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const { doc } = view.state;
    let offset = 0;
    for (let i = 0; i < doc.childCount; i += 1) {
      const child = doc.child(i);
      const dom = view.nodeDOM(offset);
      if (dom instanceof HTMLElement) {
        const rect = dom.getBoundingClientRect();
        if (event.clientY >= rect.top - 8 && event.clientY <= rect.bottom + 8) {
          blockHandle.value = computeBlockHandleForPos(view, offset, i, child);
          return;
        }
      }
      offset += child.nodeSize;
    }
  });
}

/* ---------- 表格列宽持久化与自适应保护 ---------- */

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

function tableWidthScope(docKey: string): "global" | "device" {
  return docKey.startsWith("note:") ? "global" : "device";
}

async function loadSavedTableWidths(docKey: string): Promise<number[][] | null> {
  if (tableWidthCache.has(docKey)) return tableWidthCache.get(docKey) ?? null;
  try {
    const raw = await sol.storage.get(`${TABLE_WIDTH_STORAGE_PREFIX}${docKey}`, {
      scope: tableWidthScope(docKey),
    });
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
  const scope = tableWidthScope(docKey);
  const hasWidths = all.some((row) => row.some((w) => w > 0));
  tableWidthCache.set(docKey, hasWidths ? all : null);
  void (
    hasWidths ? sol.storage.set(key, all, { scope }) : sol.storage.remove(key, { scope })
  ).catch(() => {});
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
        return tr;
      },
    }),
);

/* ---------- MarkText 核心插件封装 ---------- */

const markTextKeymapPlugin = $prose(() =>
  createMarkTextKeymapPlugin({
    onRequestLinkEdit: (view, from, to) => {
      openLinkEditorAt(view, from, to);
    },
  }),
);

const markTextInputRulesPlugin = $prose(() => createMarkTextInputRulesPlugin());

const markTextSmartInputPlugin = $prose(() =>
  createMarkTextSmartInputPlugin({
    onRequestLinkEdit: (view, from, to) => {
      openLinkEditorAt(view, from, to);
    },
  }),
);

/* ---------- 编辑器构建与生命周期 ---------- */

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
        // 解除 Milkdown 默认 Mod-e 行内代码绑定，避免与视图切换快捷键冲突
        ctx.set(inlineCodeKeymap.key, {
          ToggleInlineCode: { shortcuts: "Mod-`" },
        });
        // 将表格 Enter / Tab / Shift-Tab 交由 MarkText 引擎统一接管
        ctx.set(tableKeymap.key, {
          NextCell: { shortcuts: [] },
          PrevCell: { shortcuts: [] },
          ExitTable: { shortcuts: [] },
        });
        ctx.get(listenerCtx).markdownUpdated((_, nextMarkdown) => {
          if (id === creating) {
            emit("update", nextMarkdown);
            if (pendingSearch.query && editor.value) {
              emit("search-count", countSearchMatches());
            }
          }
        });
      })
      // 先注册图片粘贴/拖放与 MarkText 键盘、输入规则与智能输入插件，确保优先于内置 preset 处理
      .use(imageTransferPlugin)
      .use(markTextLivePlugin)
      .use(markTextKeymapPlugin)
      .use(markTextSmartInputPlugin)
      .use(markTextInputRulesPlugin)
      .use(commonmark)
      .use(tableResizePlugin)
      .use(tableColumnGuardPlugin)
      .use(gfm)
      .use(clipboard)
      .use(taskListItemView)
      .use(codeBlockView)
      .use(imageNodeView)
      .use(codeHighlightPlugin)
      .use(searchHighlightPlugin)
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
    notifyCodeBlockSummary();
    void restoreTableWidths(instance, props.docKey, id);
    if (pendingFocus) {
      const nextFocus = pendingFocus;
      pendingFocus = null;
      const active = document.activeElement;
      if (!active?.closest('input, textarea, [role="dialog"]')) {
        focus(nextFocus.atEnd);
      }
    }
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
  cancelAnimationFrame(typewriterRaf);
  activeLangPickerCloser?.();
  activeLangPickerCloser = null;
  codeBlockControllers.clear();
  quickInsert.value = null;
  formatBar.value = null;
  linkPopover.value = null;
  tableBar.value = null;
  blockHandle.value = null;
  blockMenuOpen.value = false;
  deselectActiveImage();
  const current = editor.value;
  editor.value = null;
  if (!current) return;
  try {
    await current.destroy();
  } catch {
    // 销毁失败不影响重建。
  }
  if (container.value) container.value.replaceChildren();
}

function focus(atEnd = false): void {
  const instance = editor.value;
  if (!instance) {
    // 编辑器仍在异步构建时先记录聚焦请求，待构建完成后补执行。
    pendingFocus = { atEnd };
    return;
  }
  pendingFocus = null;
  try {
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      if (atEnd) {
        const endPos = Math.max(0, view.state.doc.content.size - 1);
        view.dispatch(
          view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(endPos), -1)),
        );
      }
      view.focus();
    });
    return;
  } catch {
    // 退回 DOM 聚焦。
  }
  const surface = container.value?.querySelector<HTMLElement>(".editor");
  surface?.focus({ preventScroll: true });
}

function flush(): void {
  if (!editor.value) return;
  try {
    editor.value.action((ctx) => ctx.get(listenerCtx).flush());
  } catch {
    // 编辑器尚未就绪时忽略。
  }
}

function dismissOverlays(): boolean {
  let closed = false;
  if (activeLangPickerCloser) {
    activeLangPickerCloser();
    closed = true;
  }
  if (quickInsert.value) {
    quickInsert.value = null;
    closed = true;
  }
  if (blockMenuOpen.value) {
    blockMenuOpen.value = false;
    closed = true;
  }
  if (activeImageController?.isCropping()) {
    activeImageController.setCropping(false);
    closed = true;
  } else if (selectedImage.value) {
    deselectActiveImage();
    closed = true;
  }
  if (linkPopover.value?.editing) {
    cancelLinkPopover();
    closed = true;
  } else if (linkPopover.value) {
    linkPopover.value = null;
    closed = true;
  }
  return closed;
}

function transform(kind: BlockKindTarget): void {
  const instance = editor.value;
  if (!instance) return;
  const setHeading = (level: number) =>
    instance.action((ctx) => {
      const view = ctx.get(editorViewCtx);
      const heading = view.state.schema.nodes.heading;
      if (heading) setBlockType(heading, { level })(view.state, view.dispatch);
      else callCommand(wrapInHeadingCommand.key, level)(ctx);
    });
  const actions: Record<BlockKindTarget, () => void> = {
    paragraph: () => instance.action(callCommand(turnIntoTextCommand.key)),
    h1: () => setHeading(1),
    h2: () => setHeading(2),
    h3: () => setHeading(3),
    h4: () => setHeading(4),
    h5: () => setHeading(5),
    h6: () => setHeading(6),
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

function onHostMouseDown(event: MouseEvent): void {
  if (event.button !== 0) return;
  const target = event.target as HTMLElement | null;
  if (
    target?.closest(
      ".sol-format-bar, .sol-link-popover, .sol-quick-insert, .sol-block-gutter, .sol-table-bar, .sol-img-toolbar, .sol-image-node, .sol-code-header",
    )
  ) {
    return;
  }
  isMouseSelecting = true;
  formatBar.value = null;
  blockMenuOpen.value = false;
  deselectActiveImage();
  activeLangPickerCloser?.();
}

function onWindowMouseUp(): void {
  if (!isMouseSelecting) return;
  isMouseSelecting = false;
  const instance = editor.value;
  if (!instance) return;
  instance.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    syncFormatToolbar(view);
  });
}

function onWindowPointerDown(event: PointerEvent): void {
  const target = event.target as HTMLElement | null;
  if (!target?.closest(".sol-code-lang-wrap")) {
    activeLangPickerCloser?.();
  }
  if (!target?.closest(".sol-quick-insert")) {
    quickInsert.value = null;
  }
  if (!target?.closest(".sol-block-gutter")) {
    blockMenuOpen.value = false;
  }
  if (!target?.closest(".sol-img-toolbar, .sol-image-node")) {
    deselectActiveImage();
  }
  if (!target?.closest(".sol-link-popover") && linkPopover.value?.editing) {
    cancelLinkPopover();
  }
}

function onHostClick(event: MouseEvent): void {
  const target = event.target as HTMLElement | null;
  if (target === container.value || target === shell.value) {
    focus(true);
    return;
  }
  const anchor = target?.closest("a");
  if (!anchor) return;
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
  if (target.closest("a") || target.closest(".sol-code-header")) return;
  event.preventDefault();
  emit("menu", event.clientX, event.clientY);
}

watch(
  () => props.docKey,
  () => {
    void build(props.markdown);
  },
);

function onWindowKeyDown(event: KeyboardEvent): void {
  if (!selectedImage.value) return;
  const target = event.target as HTMLElement | null;
  if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
  if (event.key === "Escape") {
    event.preventDefault();
    if (activeImageController?.isCropping()) {
      activeImageController.setCropping(false);
    } else {
      deselectActiveImage();
    }
    return;
  }
  if (
    (event.key === "Backspace" || event.key === "Delete") &&
    !activeImageController?.isCropping()
  ) {
    event.preventDefault();
    removeSelectedImage();
  }
}

onMounted(() => {
  window.addEventListener("mouseup", onWindowMouseUp);
  window.addEventListener("pointerdown", onWindowPointerDown, true);
  window.addEventListener("keydown", onWindowKeyDown);
  void build(props.markdown);
});

onBeforeUnmount(() => {
  window.removeEventListener("mouseup", onWindowMouseUp);
  window.removeEventListener("pointerdown", onWindowPointerDown, true);
  window.removeEventListener("keydown", onWindowKeyDown);
  creating += 1;
  pendingFocus = null;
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
      const matches = query ? findProseMatches(view.state.doc, query, caseSensitive) : [];
      count = matches.length;
      if (count > 0 && scroll) {
        const normalized = ((activeIndex % count) + count) % count;
        const targetMatch = matches[normalized];
        if (targetMatch) {
          // 命中折叠代码块内的匹配项时自动展开该代码块
          expandCodeBlockContaining(targetMatch.from);
        }
      }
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

function replaceMarkdown(next: string): void {
  void build(next);
}

defineExpose({
  focus,
  flush,
  transform,
  setSearch,
  replaceMarkdown,
  foldAllCodeBlocks,
  dismissOverlays,
});
</script>

<template>
  <div
    ref="shell"
    class="sol-edit-shell"
    :class="{ 'is-focus-mode': focusMode }"
    @mousedown="onHostMouseDown"
    @mousemove="onShellMouseMove"
    @click="onHostClick"
  >
    <div
      ref="container"
      class="sol-markdown sol-preview sol-edit-host"
      @contextmenu="onHostContextmenu"
    ></div>

    <div
      v-if="dragDropLine"
      class="sol-block-drop-line"
      :style="{
        top: `${dragDropLine.top}px`,
        left: `${dragDropLine.left}px`,
        width: `${dragDropLine.width}px`,
      }"
      aria-hidden="true"
    />

    <BlockHandle
      v-if="blockHandle"
      :top="blockHandle.top"
      :left="blockHandle.left"
      :badge="blockHandle.badge"
      :menu-open="blockMenuOpen"
      :can-move-up="blockHandle.canMoveUp"
      :can-move-down="blockHandle.canMoveDown"
      @quick-add="onQuickAddFromHandle"
      @toggle-menu="onToggleBlockMenu"
      @start-drag="onStartBlockDrag"
      @turn-into="onTurnIntoFromHandle"
      @action="onActionFromHandle"
    />

    <QuickInsertMenu
      v-if="quickInsert"
      ref="quickInsertRef"
      :top="quickInsert.top"
      :left="quickInsert.left"
      :query="quickInsert.query"
      :active-index="quickInsert.activeIndex"
      @select="applyQuickInsert"
      @hover="quickInsert = quickInsert ? { ...quickInsert, activeIndex: $event } : null"
    />

    <FormatToolbar
      v-if="formatBar"
      :top="formatBar.top"
      :left="formatBar.left"
      :active="formatBar.active"
      @action="runFormatAction"
    />

    <LinkPopover
      v-if="linkPopover"
      :top="linkPopover.top"
      :left="linkPopover.left"
      :label="linkPopover.label"
      :href="linkPopover.href"
      :editing="linkPopover.editing"
      @open="emit('open-link', $event)"
      @copy="copyRawText($event)"
      @unlink="unlinkPopover"
      @start-edit="linkPopover = linkPopover ? { ...linkPopover, editing: true } : null"
      @save="saveLinkPopover"
      @cancel="cancelLinkPopover"
    />

    <TableToolbar
      v-if="tableBar"
      :top="tableBar.top"
      :left="tableBar.left"
      :alignment="tableBar.alignment"
      @action="runTableAction"
    />

    <ImageToolbar
      v-if="selectedImage"
      ref="imageToolbarRef"
      :top="selectedImage.top"
      :left="selectedImage.left"
      :src="selectedImage.src"
      :is-local-asset="selectedImage.isLocalAsset"
      :width="selectedImage.width"
      :height="selectedImage.height"
      :natural-width="selectedImage.naturalWidth"
      :natural-height="selectedImage.naturalHeight"
      :max-width="selectedImage.maxWidth"
      :align="selectedImage.align"
      :style-kind="selectedImage.styleKind"
      :link="selectedImage.link"
      :has-caption="selectedImage.hasCaption"
      :cropping="selectedImage.cropping"
      @rotate="onImageRotate"
      @toggle-crop="onImageToggleCrop"
      @resize="onImageResize"
      @update-link="onImageUpdateLink"
      @toggle-caption="onImageToggleCaption"
      @set-align="onImageSetAlign"
      @set-style="onImageSetStyle"
      @sync-style-all="onImageSyncAll('style')"
      @sync-width-all="onImageSyncAll('width')"
      @remove="removeSelectedImage"
      @restore-focus="restoreEditorFocus"
    />
  </div>
</template>
