<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { Compartment, EditorState, type EditorSelection, type Text } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
  type DecorationSet,
  type ViewUpdate,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import {
  HighlightStyle,
  bracketMatching,
  foldGutter,
  foldKeymap,
  indentOnInput,
  indentUnit,
  syntaxHighlighting,
} from "@codemirror/language";
import {
  SearchQuery,
  findNext,
  findPrevious,
  getSearchQuery,
  highlightSelectionMatches,
  replaceAll,
  replaceNext,
  search,
  selectNextOccurrence,
  setSearchQuery,
} from "@codemirror/search";
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { tags } from "@lezer/highlight";
import {
  PhArrowDown,
  PhArrowUp,
  PhArrowsClockwise,
  PhCaretRight,
  PhRepeat,
  PhX,
} from "@phosphor-icons/vue";
import { getLoadedLanguageExtension, loadLanguageExtension } from "../lib/languages.js";
import CodeMinimap from "./CodeMinimap.vue";

export interface CursorSnapshot {
  line: number;
  column: number;
  selectionLength: number;
  selectionCount: number;
  lineCount: number;
}

const props = withDefaults(
  defineProps<{
    tabId: string;
    modelValue: string;
    languageId: string;
    tabSize?: number;
    wordWrap?: boolean;
    fontSize?: number;
    readOnly?: boolean;
    initialScrollTop?: number;
    minimapOpen?: boolean;
  }>(),
  {
    tabSize: 2,
    wordWrap: true,
    fontSize: 13,
    readOnly: false,
    initialScrollTop: 0,
    minimapOpen: true,
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
  dirty: [];
  cursorChange: [snapshot: CursorSnapshot];
  save: [];
  editorContextMenu: [event: MouseEvent];
}>();

const container = ref<HTMLElement | null>(null);
const findInputRef = ref<HTMLInputElement | null>(null);
const replaceInputRef = ref<HTMLInputElement | null>(null);

// ---------- VSCode 风格悬浮查找替换状态 ----------
const MAX_COUNTED_MATCHES = 2000;
const LARGE_DOC_CHAR_THRESHOLD = 32 * 1024;
const findOpen = ref(false);
const replaceExpanded = ref(false);
const searchText = ref("");
const replaceText = ref("");
const caseSensitive = ref(false);
const wholeWord = ref(false);
const useRegexp = ref(false);
const matchCount = ref(0);
const matchCountCapped = ref(false);
const activeMatchIndex = ref(0);
const invalidRegexp = ref(false);

// ---------- 原生 CodeMirror scrollDOM + Shadcn 浮层滚动条与 Minimap 同步 ----------
const currentLine = ref(1);
const currentDoc = shallowRef<Text | null>(null);
const currentState = shallowRef<EditorState | null>(null);
const scrollTop = ref(0);
const scrollHeight = ref(0);
const viewportHeight = ref(0);
const firstVisibleLine = ref(1);
const lastVisibleLine = ref(1);
const scrollLeft = ref(0);
const scrollWidth = ref(0);
const viewportWidth = ref(0);
const gutterWidth = ref(0);

const vScrollTrackRef = ref<HTMLElement | null>(null);
const hScrollTrackRef = ref<HTMLElement | null>(null);
const draggingAxis = ref<"" | "y" | "x">("");
let dragStartCoord = 0;
let dragStartScroll = 0;
let dragTrackTravel = 1;
let dragMaxScroll = 0;

interface CachedTabState {
  state: EditorState;
  languageId: string;
  tabSize: number;
  wordWrap: boolean;
  fontSize: number;
  readOnly: boolean;
  docRef: string;
}

const MAX_CACHED_TAB_STATES = 24;
const tabStateCache = new Map<string, CachedTabState>();
let lastEmittedDoc = "";
let activeStateTabId = "";
let pendingEmitTimer: ReturnType<typeof setTimeout> | null = null;
let hasPendingDocEmit = false;
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null;

function flushContent(): void {
  if (pendingEmitTimer) {
    clearTimeout(pendingEmitTimer);
    pendingEmitTimer = null;
  }
  if (!hasPendingDocEmit || !view) return;
  hasPendingDocEmit = false;
  const nextText = view.state.doc.toString();
  lastEmittedDoc = nextText;
  emit("update:modelValue", nextText);
}

function saveTabState(tabId: string): void {
  if (!view || !tabId) return;
  tabStateCache.delete(tabId);
  tabStateCache.set(tabId, {
    state: view.state,
    languageId: props.languageId,
    tabSize: props.tabSize,
    wordWrap: props.wordWrap,
    fontSize: props.fontSize,
    readOnly: props.readOnly,
    docRef: lastEmittedDoc,
  });
  while (tabStateCache.size > MAX_CACHED_TAB_STATES) {
    const oldest = tabStateCache.keys().next().value;
    if (oldest !== undefined) tabStateCache.delete(oldest);
    else break;
  }
}

function evictTabState(tabId: string): void {
  tabStateCache.delete(tabId);
}

let containerResizeObserver: ResizeObserver | null = null;
let metricsRaf: number | null = null;

function syncScrollMetrics(): void {
  metricsRaf = null;
  const el = view?.scrollDOM;
  if (!el || !view) return;
  const st = el.scrollTop;
  const ch = el.clientHeight;
  scrollTop.value = st;
  scrollHeight.value = el.scrollHeight;
  viewportHeight.value = ch;
  scrollLeft.value = el.scrollLeft;
  scrollWidth.value = el.scrollWidth;
  viewportWidth.value = el.clientWidth;
  const gutters = view.dom.querySelector<HTMLElement>(".cm-gutters");
  gutterWidth.value = gutters?.offsetWidth ?? 0;

  // 直接从 CodeMirror 高度表 O(log N) 读取当前可见逻辑行范围，
  // 彻底消除自动换行、代码折叠与底部留白导致的 Minimap 偏移。
  const doc = view.state.doc;
  if (doc.lines > 0 && ch > 0) {
    const topBlock = view.lineBlockAtHeight(Math.max(0, st));
    const topLine = doc.lineAt(topBlock.from).number;
    const topFrac =
      topBlock.height > 0 ? Math.min(1, Math.max(0, (st - topBlock.top) / topBlock.height)) : 0;
    const first = topLine + topFrac;

    const maxBottom = Math.max(0, view.contentHeight);
    const botY = Math.min(maxBottom, st + ch);
    const botBlock = view.lineBlockAtHeight(Math.max(0, botY - 0.5));
    const botLine = doc.lineAt(botBlock.from).number;
    const botFrac =
      botBlock.height > 0 ? Math.min(1, Math.max(0, (botY - botBlock.top) / botBlock.height)) : 1;
    firstVisibleLine.value = first;
    lastVisibleLine.value = Math.min(doc.lines + 1, Math.max(first, botLine + botFrac));
  } else {
    firstVisibleLine.value = 1;
    lastVisibleLine.value = Math.max(1, doc.lines + 1);
  }
}

function scheduleSyncScrollMetrics(): void {
  if (metricsRaf !== null) return;
  metricsRaf = requestAnimationFrame(syncScrollMetrics);
}

function onEditorScroll(): void {
  scheduleSyncScrollMetrics();
}

const vScrollMetrics = computed(() => {
  const maxScroll = Math.max(0, scrollHeight.value - viewportHeight.value);
  if (maxScroll <= 1 || viewportHeight.value <= 0) {
    return { visible: false, size: 0, offset: 0, travel: 0, maxScroll: 0 };
  }
  const track = Math.max(1, viewportHeight.value - 2);
  const size = Math.max(24, Math.min(track, (viewportHeight.value / scrollHeight.value) * track));
  const travel = Math.max(0, track - size);
  const ratio = Math.min(1, Math.max(0, scrollTop.value / maxScroll));
  return { visible: true, size, offset: ratio * travel, travel, maxScroll };
});

const hScrollMetrics = computed(() => {
  const maxScroll = Math.max(0, scrollWidth.value - viewportWidth.value);
  const codeViewportWidth = Math.max(0, viewportWidth.value - gutterWidth.value);
  if (props.wordWrap || maxScroll <= 1 || codeViewportWidth <= 0) {
    return { visible: false, size: 0, offset: 0, travel: 0, maxScroll: 0 };
  }
  const track = Math.max(1, codeViewportWidth - 8);
  const size = Math.max(24, Math.min(track, (viewportWidth.value / scrollWidth.value) * track));
  const travel = Math.max(0, track - size);
  const ratio = Math.min(1, Math.max(0, scrollLeft.value / maxScroll));
  return { visible: true, size, offset: ratio * travel, travel, maxScroll };
});

function startScrollbarDrag(axis: "y" | "x", event: PointerEvent): void {
  const scroller = view?.scrollDOM;
  if (!scroller || event.button !== 0) return;
  const metrics = axis === "y" ? vScrollMetrics.value : hScrollMetrics.value;
  if (!metrics.visible || metrics.travel <= 0) return;

  const trackEl = axis === "y" ? vScrollTrackRef.value : hScrollTrackRef.value;
  if (!trackEl) return;
  const rect = trackEl.getBoundingClientRect();
  const pointerPos = axis === "y" ? event.clientY - rect.top : event.clientX - rect.left;
  const insideThumb = pointerPos >= metrics.offset && pointerPos <= metrics.offset + metrics.size;

  if (!insideThumb) {
    const targetOffset = Math.max(0, Math.min(metrics.travel, pointerPos - metrics.size / 2));
    const nextScroll = (targetOffset / metrics.travel) * metrics.maxScroll;
    if (axis === "y") scroller.scrollTop = nextScroll;
    else scroller.scrollLeft = nextScroll;
    syncScrollMetrics();
  }

  draggingAxis.value = axis;
  dragStartCoord = axis === "y" ? event.clientY : event.clientX;
  dragStartScroll = axis === "y" ? scroller.scrollTop : scroller.scrollLeft;
  dragTrackTravel = metrics.travel;
  dragMaxScroll = metrics.maxScroll;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);
}

function moveScrollbarDrag(axis: "y" | "x", event: PointerEvent): void {
  if (draggingAxis.value !== axis || !view) return;
  const delta = (axis === "y" ? event.clientY : event.clientX) - dragStartCoord;
  const next = Math.max(
    0,
    Math.min(dragMaxScroll, dragStartScroll + (delta / dragTrackTravel) * dragMaxScroll),
  );
  if (axis === "y") view.scrollDOM.scrollTop = next;
  else view.scrollDOM.scrollLeft = next;
  scheduleSyncScrollMetrics();
}

function endScrollbarDrag(): void {
  draggingAxis.value = "";
}

function onScrollbarWheel(axis: "y" | "x", event: WheelEvent): void {
  const scroller = view?.scrollDOM;
  if (!scroller) return;
  if (axis === "y") scroller.scrollTop += event.deltaY;
  else scroller.scrollLeft += event.deltaX || event.deltaY;
  scheduleSyncScrollMetrics();
}

function scrollEditorTo(nextScrollTop: number): void {
  const el = view?.scrollDOM;
  if (!el) return;
  el.scrollTop = nextScrollTop;
  scheduleSyncScrollMetrics();
}

function scrollEditorToLine(lineNumber: number): void {
  if (!view) return;
  const clamped = Math.max(1, Math.min(lineNumber, view.state.doc.lines));
  const line = view.state.doc.line(clamped);
  const block = view.lineBlockAt(line.from);
  const targetTop = Math.max(0, block.top + block.height / 2 - view.scrollDOM.clientHeight / 2);
  view.scrollDOM.scrollTop = targetTop;
  scheduleSyncScrollMetrics();
}

function wheelEditorBy(deltaY: number): void {
  const el = view?.scrollDOM;
  if (!el) return;
  el.scrollTop += deltaY;
  scheduleSyncScrollMetrics();
}

const matchLabel = computed(() => {
  if (!searchText.value) return "无结果";
  if (invalidRegexp.value || matchCount.value === 0) return "无结果";
  const totalText = matchCountCapped.value ? `${matchCount.value}+` : String(matchCount.value);
  if (activeMatchIndex.value > 0) {
    return `第 ${activeMatchIndex.value} 项，共 ${totalText} 项`;
  }
  return `共 ${totalText} 项`;
});

let view: EditorView | null = null;
let suppressEmit = false;
let languageRequestToken = 0;

// macOS WKWebView 在右键点击 contenteditable 区域时，原生 EventHandler 会在 JS
// mousedown preventDefault 之后仍自动选中光标下单词。通过快照选区 + 事务过滤器 +
// DOM Selection 回滚，彻底消除右键自动选词。
const isMacPlatform =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
let rightClickGuarding = false;
let rightClickRestoring = false;
let rightClickSnapshot: EditorSelection | null = null;
let rightClickGuardTimer: ReturnType<typeof setTimeout> | null = null;

function isSecondaryClick(event: MouseEvent): boolean {
  return event.button === 2 || (isMacPlatform && event.button === 0 && event.ctrlKey);
}

function clearRightClickGuard(): void {
  if (rightClickGuardTimer) {
    clearTimeout(rightClickGuardTimer);
    rightClickGuardTimer = null;
  }
  rightClickGuarding = false;
  rightClickSnapshot = null;
}

function restoreRightClickSelection(): void {
  if (!view || !rightClickSnapshot) return;
  const targetSelection = rightClickSnapshot;
  const domSel = window.getSelection();
  // 若原生 WebKit 已经强行高亮了单词，先清理 DOM 选区，再让 CodeMirror 重新按快照同步选区。
  if (domSel && domSel.rangeCount > 0 && container.value?.contains(domSel.anchorNode)) {
    domSel.removeAllRanges();
  }
  rightClickRestoring = true;
  try {
    view.dispatch({ selection: targetSelection });
  } finally {
    rightClickRestoring = false;
  }
}

function beginRightClickGuard(event: MouseEvent): void {
  if (!view || !isSecondaryClick(event)) return;
  if (!rightClickGuarding) {
    rightClickSnapshot = view.state.selection;
  }
  rightClickGuarding = true;
  if (rightClickGuardTimer) clearTimeout(rightClickGuardTimer);
  rightClickGuardTimer = setTimeout(() => {
    restoreRightClickSelection();
    clearRightClickGuard();
  }, 320);
  event.preventDefault();
}

function handleGlobalSelectionChange(): void {
  if (!rightClickGuarding || rightClickRestoring) return;
  restoreRightClickSelection();
}

function handleGlobalMouseup(event: MouseEvent): void {
  if (!rightClickGuarding || !isSecondaryClick(event)) return;
  restoreRightClickSelection();
  setTimeout(() => {
    restoreRightClickSelection();
    clearRightClickGuard();
  }, 40);
}

const languageCompartment = new Compartment();
const tabSizeCompartment = new Compartment();
const wrapCompartment = new Compartment();
const fontSizeCompartment = new Compartment();
const readOnlyCompartment = new Compartment();

const solHighlightStyle = HighlightStyle.define([
  {
    tag: [tags.comment, tags.lineComment, tags.blockComment, tags.docComment],
    class: "cm-tok-comment",
  },
  {
    tag: [
      tags.keyword,
      tags.controlKeyword,
      tags.operatorKeyword,
      tags.definitionKeyword,
      tags.moduleKeyword,
    ],
    class: "cm-tok-keyword",
  },
  { tag: [tags.string, tags.special(tags.string), tags.regexp], class: "cm-tok-string" },
  { tag: [tags.number, tags.integer, tags.float], class: "cm-tok-number" },
  { tag: [tags.bool, tags.null, tags.atom, tags.self], class: "cm-tok-literal" },
  {
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName)],
    class: "cm-tok-func",
  },
  { tag: [tags.typeName, tags.className, tags.namespace], class: "cm-tok-type" },
  { tag: [tags.tagName], class: "cm-tok-tag" },
  { tag: [tags.attributeName, tags.propertyName], class: "cm-tok-attr" },
  { tag: [tags.variableName], class: "cm-tok-var" },
  { tag: [tags.operator, tags.punctuation], class: "cm-tok-op" },
  { tag: [tags.heading], class: "cm-tok-heading" },
  { tag: [tags.link, tags.url], class: "cm-tok-link" },
  { tag: [tags.meta, tags.processingInstruction], class: "cm-tok-meta" },
  { tag: [tags.emphasis], fontStyle: "italic" },
  { tag: [tags.strong], fontWeight: "600" },
  { tag: [tags.strikethrough], textDecoration: "line-through" },
  { tag: [tags.invalid], class: "cm-tok-invalid" },
]);

const searchMatchMark = Decoration.mark({ class: "cm-searchMatch" });
const searchSelectedMark = Decoration.mark({ class: "cm-searchMatch cm-searchMatch-selected" });

const visibleSearchHighlighter = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(editorView: EditorView) {
      this.decorations = this.build(editorView);
    }

    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.selectionSet ||
        update.transactions.some((tr) => tr.effects.some((e) => e.is(setSearchQuery)))
      ) {
        this.decorations = this.build(update.view);
      }
    }

    build(editorView: EditorView): DecorationSet {
      const query = getSearchQuery(editorView.state);
      if (!query.search || !query.valid) return Decoration.none;
      const sel = editorView.state.selection.main;
      const marks = [];
      for (const { from, to } of editorView.visibleRanges) {
        const cursor = query.getCursor(editorView.state.doc, from, to);
        let step = cursor.next();
        let count = 0;
        while (!step.done && count < 500) {
          if (step.value.from < step.value.to) {
            const isSelected = step.value.from === sel.from && step.value.to === sel.to;
            marks.push(
              (isSelected ? searchSelectedMark : searchMatchMark).range(
                step.value.from,
                step.value.to,
              ),
            );
            count += 1;
          }
          step = cursor.next();
        }
      }
      return Decoration.set(marks, true);
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
  },
);

const solBaseTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--background)",
    color: "var(--foreground)",
    fontFamily: "var(--font-mono)",
  },
  ".cm-scroller": {
    overflow: "auto",
    fontFamily: "var(--font-mono)",
    lineHeight: "1.65",
    scrollbarWidth: "none",
  },
  ".cm-content": {
    padding: "0 0 64px",
    caretColor: "var(--foreground)",
  },
  ".cm-line": {
    padding: "0 12px 0 2px",
  },
  ".cm-gutters": {
    backgroundColor: "var(--background)",
    color: "var(--muted-foreground)",
    borderRight: "1px solid var(--border-subtle)",
    paddingLeft: "0",
    paddingRight: "0",
    userSelect: "none",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    padding: "0 2px 0 6px",
    minWidth: "24px",
    textAlign: "right",
    fontSize: "0.88em",
    fontVariantNumeric: "tabular-nums",
    opacity: "0.42",
    transition: "opacity 120ms ease, color 120ms ease",
  },
  ".cm-activeLineGutter": {
    backgroundColor: "transparent",
    color: "var(--foreground)",
    opacity: "0.95 !important",
    fontWeight: "500",
  },
  ".cm-activeLine": {
    backgroundColor: "var(--editor-active-line)",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--foreground)",
    borderLeftWidth: "1.5px",
  },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
    {
      backgroundColor: "var(--editor-selection)",
    },
  ".cm-selectionMatch": {
    backgroundColor: "var(--editor-match)",
    borderRadius: "2px",
  },
  ".cm-searchMatch": {
    backgroundColor: "var(--editor-search-match)",
    outline: "1px solid var(--editor-search-match-border)",
    borderRadius: "2px",
  },
  ".cm-searchMatch.cm-searchMatch-selected": {
    backgroundColor: "var(--editor-search-selected)",
    color: "var(--editor-search-selected-fg) !important",
    outline: "1.5px solid var(--editor-search-selected-border)",
    boxShadow: "0 0 0 2px var(--editor-search-selected-glow)",
    borderRadius: "2px",
    position: "relative",
    zIndex: "1",
  },
  ".cm-searchMatch.cm-searchMatch-selected *": {
    color: "inherit !important",
  },
  ".cm-matchingBracket, .cm-nonmatchingBracket": {
    backgroundColor: "var(--editor-bracket)",
    outline: "1px solid var(--border)",
    borderRadius: "2px",
  },
  ".cm-foldGutter": {
    width: "12px",
  },
  ".cm-foldGutter .cm-gutterElement": {
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    width: "12px",
    padding: "0",
    cursor: "pointer",
    opacity: "0",
    transition: "opacity 120ms ease",
  },
  ".cm-gutters:hover .cm-foldGutter .cm-gutterElement": {
    opacity: "0.65",
  },
  ".cm-foldGutter .cm-gutterElement:hover": {
    opacity: "1 !important",
    color: "var(--foreground)",
  },
  ".cm-foldGutter .cm-gutterElement span[data-folded='true']": {
    opacity: "0.9",
  },
  ".cm-foldPlaceholder": {
    backgroundColor: "var(--chip)",
    border: "1px solid var(--border)",
    color: "var(--muted-foreground)",
    borderRadius: "4px",
    padding: "0 5px",
    margin: "0 3px",
  },
});

function fontSizeExtension(size: number) {
  return EditorView.theme({
    "&": { fontSize: `${size}px` },
  });
}

function emitCursor(state: EditorState): void {
  const main = state.selection.main;
  const line = state.doc.lineAt(main.head);
  currentLine.value = line.number;
  const selectionLength = state.selection.ranges.reduce(
    (sum, range) => sum + Math.abs(range.to - range.from),
    0,
  );
  emit("cursorChange", {
    line: line.number,
    column: main.head - line.from + 1,
    selectionLength,
    selectionCount: state.selection.ranges.length,
    lineCount: state.doc.lines,
  });
}

function makeQuery(): SearchQuery {
  return new SearchQuery({
    search: searchText.value,
    replace: replaceText.value,
    caseSensitive: caseSensitive.value,
    wholeWord: wholeWord.value,
    regexp: useRegexp.value,
  });
}

function recomputeMatchStats(): void {
  if (!view || !findOpen.value || !searchText.value) {
    matchCount.value = 0;
    matchCountCapped.value = false;
    activeMatchIndex.value = 0;
    invalidRegexp.value = false;
    return;
  }
  const query = makeQuery();
  if (!query.valid) {
    invalidRegexp.value = true;
    matchCount.value = 0;
    matchCountCapped.value = false;
    activeMatchIndex.value = 0;
    return;
  }
  invalidRegexp.value = false;
  const sel = view.state.selection.main;
  const cursor = query.getCursor(view.state.doc);
  let total = 0;
  let active = 0;
  let capped = false;
  let step = cursor.next();
  while (!step.done) {
    total += 1;
    if (step.value.from === sel.from && step.value.to === sel.to) {
      active = total;
    } else if (active === 0 && step.value.from >= sel.from && step.value.to <= sel.to) {
      active = total;
    }
    if (total >= MAX_COUNTED_MATCHES) {
      capped = true;
      break;
    }
    step = cursor.next();
  }
  matchCount.value = total;
  matchCountCapped.value = capped;
  activeMatchIndex.value = active;
}

function syncSearchQuery(jumpToFirst = false): void {
  if (!view) return;
  if (!findOpen.value) {
    view.dispatch({ effects: setSearchQuery.of(new SearchQuery({ search: "" })) });
    recomputeMatchStats();
    return;
  }
  const query = makeQuery();
  if (!query.valid) {
    invalidRegexp.value = true;
    matchCount.value = 0;
    activeMatchIndex.value = 0;
    return;
  }
  invalidRegexp.value = false;
  view.dispatch({ effects: setSearchQuery.of(query) });
  if (jumpToFirst && searchText.value) {
    const sel = view.state.selection.main;
    const cursor = query.getCursor(view.state.doc, sel.from);
    const first = cursor.next();
    if (!first.done) {
      view.dispatch({
        selection: { anchor: first.value.from, head: first.value.to },
        effects: EditorView.scrollIntoView(first.value.from, { y: "center" }),
      });
    } else {
      findNext(view);
    }
  }
  recomputeMatchStats();
}

function openFind(withReplace = false): void {
  if (view) {
    const sel = view.state.selection.main;
    if (!sel.empty && sel.to - sel.from <= 160) {
      const selected = view.state.sliceDoc(sel.from, sel.to);
      if (!selected.includes("\n")) {
        searchText.value = selected;
      }
    }
  }
  findOpen.value = true;
  if (withReplace) replaceExpanded.value = true;
  syncSearchQuery(false);
  void nextTick(() => {
    if (withReplace && searchText.value) {
      replaceInputRef.value?.focus();
      replaceInputRef.value?.select();
    } else {
      findInputRef.value?.focus();
      findInputRef.value?.select();
    }
  });
}

function closeFind(): void {
  if (!findOpen.value) return;
  findOpen.value = false;
  syncSearchQuery(false);
  view?.focus();
}

function stepFindNext(): void {
  if (!view || !searchText.value) return;
  findNext(view);
  recomputeMatchStats();
}

function stepFindPrev(): void {
  if (!view || !searchText.value) return;
  findPrevious(view);
  recomputeMatchStats();
}

function runReplaceNext(): void {
  if (!view || !searchText.value || props.readOnly) return;
  syncSearchQuery(false);
  replaceNext(view);
  recomputeMatchStats();
}

function runReplaceAll(): void {
  if (!view || !searchText.value || props.readOnly) return;
  syncSearchQuery(false);
  replaceAll(view);
  recomputeMatchStats();
}

function onFindKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeFind();
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    if (event.shiftKey) stepFindPrev();
    else stepFindNext();
  }
}

function onReplaceKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeFind();
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    if (event.metaKey || event.ctrlKey) runReplaceAll();
    else runReplaceNext();
  }
}

watch([searchText, caseSensitive, wholeWord, useRegexp], () => {
  if (!findOpen.value) return;
  if (searchDebounceTimer) {
    clearTimeout(searchDebounceTimer);
    searchDebounceTimer = null;
  }
  const isLarge = (view?.state.doc.length ?? 0) > 64 * 1024;
  if (isLarge) {
    searchDebounceTimer = setTimeout(() => {
      searchDebounceTimer = null;
      syncSearchQuery(true);
    }, 65);
  } else {
    syncSearchQuery(true);
  }
});

watch(replaceText, () => {
  if (findOpen.value) syncSearchQuery(false);
});

async function applyLanguage(languageId: string): Promise<void> {
  const token = ++languageRequestToken;
  const cached = getLoadedLanguageExtension(languageId);
  if (cached !== undefined) {
    if (!view) return;
    view.dispatch({
      effects: languageCompartment.reconfigure(cached ?? []),
    });
    return;
  }
  const support = await loadLanguageExtension(languageId);
  if (token !== languageRequestToken || !view) return;
  view.dispatch({
    effects: languageCompartment.reconfigure(support ?? []),
  });
}

function createEditorState(doc: string, languageId: string): EditorState {
  const syncLanguage = getLoadedLanguageExtension(languageId);
  return EditorState.create({
    doc,
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      foldGutter({
        markerDOM: (open) => {
          const span = document.createElement("span");
          span.textContent = open ? "▾" : "▸";
          span.dataset.folded = open ? "false" : "true";
          span.style.fontSize = "11px";
          span.style.lineHeight = "1";
          return span;
        },
      }),
      drawSelection(),
      dropCursor(),
      EditorState.allowMultipleSelections.of(true),
      indentOnInput(),
      syntaxHighlighting(solHighlightStyle),
      bracketMatching(),
      closeBrackets(),
      rectangularSelection(),
      crosshairCursor(),
      highlightActiveLine(),
      highlightSelectionMatches({ maxMatches: 200 }),
      search(),
      visibleSearchHighlighter,
      solBaseTheme,
      // 阻止 macOS WKWebView 右键自动选中光标下单词，并转发给自定义右键菜单
      EditorState.transactionFilter.of((tr) => {
        if (rightClickGuarding && !rightClickRestoring && !tr.docChanged && tr.selection) {
          return [];
        }
        return tr;
      }),
      EditorView.domEventHandlers({
        pointerdown(event) {
          if (isSecondaryClick(event)) {
            beginRightClickGuard(event);
            return true;
          }
          return false;
        },
        mousedown(event) {
          if (isSecondaryClick(event)) {
            beginRightClickGuard(event);
            return true;
          }
          return false;
        },
        contextmenu(event) {
          event.preventDefault();
          restoreRightClickSelection();
          queueMicrotask(() => restoreRightClickSelection());
          setTimeout(() => {
            restoreRightClickSelection();
            clearRightClickGuard();
          }, 0);
          emit("editorContextMenu", event);
          return true;
        },
      }),
      languageCompartment.of(syncLanguage ?? []),
      tabSizeCompartment.of([
        EditorState.tabSize.of(props.tabSize),
        indentUnit.of(" ".repeat(props.tabSize)),
      ]),
      wrapCompartment.of(props.wordWrap ? EditorView.lineWrapping : []),
      fontSizeCompartment.of(fontSizeExtension(props.fontSize)),
      readOnlyCompartment.of(EditorState.readOnly.of(props.readOnly)),
      keymap.of([
        {
          key: "Mod-f",
          run: () => {
            openFind(false);
            return true;
          },
        },
        {
          key: "Mod-h",
          run: () => {
            openFind(true);
            return true;
          },
        },
        {
          key: "Mod-Alt-f",
          run: () => {
            openFind(true);
            return true;
          },
        },
        {
          key: "Mod-d",
          run: selectNextOccurrence,
          preventDefault: true,
        },
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...historyKeymap,
        ...foldKeymap,
        indentWithTab,
      ]),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          currentDoc.value = update.state.doc;
          currentState.value = update.state;
          if (!suppressEmit) {
            if (update.state.doc.length <= LARGE_DOC_CHAR_THRESHOLD) {
              const nextText = update.state.doc.toString();
              lastEmittedDoc = nextText;
              hasPendingDocEmit = false;
              emit("update:modelValue", nextText);
            } else {
              if (!hasPendingDocEmit) {
                hasPendingDocEmit = true;
                emit("dirty");
              }
              if (pendingEmitTimer) clearTimeout(pendingEmitTimer);
              pendingEmitTimer = setTimeout(flushContent, 220);
            }
          }
        }
        if (update.selectionSet || update.docChanged) {
          emitCursor(update.state);
          if (findOpen.value && !searchDebounceTimer) recomputeMatchStats();
        }
        if (update.docChanged || update.geometryChanged) {
          scheduleSyncScrollMetrics();
        }
      }),
    ],
  });
}

onMounted(() => {
  if (!container.value) return;
  activeStateTabId = props.tabId;
  lastEmittedDoc = props.modelValue;
  view = new EditorView({
    state: createEditorState(props.modelValue, props.languageId),
    parent: container.value,
  });
  currentDoc.value = view.state.doc;
  currentState.value = view.state;
  emitCursor(view.state);

  if (props.initialScrollTop > 0) {
    view.scrollDOM.scrollTop = props.initialScrollTop;
  }
  view.scrollDOM.addEventListener("scroll", onEditorScroll, { passive: true });
  containerResizeObserver = new ResizeObserver(scheduleSyncScrollMetrics);
  containerResizeObserver.observe(container.value);
  scheduleSyncScrollMetrics();
  void nextTick(scheduleSyncScrollMetrics);

  if (getLoadedLanguageExtension(props.languageId) === undefined) {
    void applyLanguage(props.languageId);
  }
  document.addEventListener("selectionchange", handleGlobalSelectionChange);
  window.addEventListener("mouseup", handleGlobalMouseup, true);
});

onBeforeUnmount(() => {
  flushContent();
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer);
  if (metricsRaf !== null) cancelAnimationFrame(metricsRaf);
  view?.scrollDOM.removeEventListener("scroll", onEditorScroll);
  containerResizeObserver?.disconnect();
  document.removeEventListener("selectionchange", handleGlobalSelectionChange);
  window.removeEventListener("mouseup", handleGlobalMouseup, true);
  clearRightClickGuard();
  tabStateCache.clear();
  view?.destroy();
  view = null;
});

watch(
  () => props.tabId,
  (nextTabId, prevTabId) => {
    if (!view) return;
    flushContent();
    if (prevTabId && prevTabId === activeStateTabId) {
      saveTabState(prevTabId);
    }
    activeStateTabId = nextTabId;
    const cached = tabStateCache.get(nextTabId);
    let needAsyncLanguage = false;

    suppressEmit = true;
    try {
      if (cached && cached.docRef === props.modelValue) {
        // 命中缓存：直接复用已有 EditorState（保留语法树、高度缓存、折叠与撤销栈）
        view.setState(cached.state);
        const effects = [];
        if (cached.tabSize !== props.tabSize) {
          effects.push(
            tabSizeCompartment.reconfigure([
              EditorState.tabSize.of(props.tabSize),
              indentUnit.of(" ".repeat(props.tabSize)),
            ]),
          );
        }
        if (cached.wordWrap !== props.wordWrap) {
          effects.push(wrapCompartment.reconfigure(props.wordWrap ? EditorView.lineWrapping : []));
        }
        if (cached.fontSize !== props.fontSize) {
          effects.push(fontSizeCompartment.reconfigure(fontSizeExtension(props.fontSize)));
        }
        if (cached.readOnly !== props.readOnly) {
          effects.push(readOnlyCompartment.reconfigure(EditorState.readOnly.of(props.readOnly)));
        }
        if (cached.languageId !== props.languageId) {
          const syncLang = getLoadedLanguageExtension(props.languageId);
          if (syncLang !== undefined) {
            effects.push(languageCompartment.reconfigure(syncLang ?? []));
          } else {
            needAsyncLanguage = true;
          }
        }
        if (effects.length) {
          view.dispatch({ effects });
        }
      } else {
        view.setState(createEditorState(props.modelValue, props.languageId));
        needAsyncLanguage = getLoadedLanguageExtension(props.languageId) === undefined;
      }
      lastEmittedDoc = props.modelValue;
      hasPendingDocEmit = false;
      currentDoc.value = view.state.doc;
      currentState.value = view.state;
      view.scrollDOM.scrollTop = props.initialScrollTop;
      emitCursor(view.state);
    } finally {
      suppressEmit = false;
    }

    if (findOpen.value) syncSearchQuery(false);
    if (needAsyncLanguage) {
      void applyLanguage(props.languageId);
    }
    scheduleSyncScrollMetrics();
  },
);

watch(
  () => props.modelValue,
  (next) => {
    if (!view || next === lastEmittedDoc) return;
    lastEmittedDoc = next;
    const currentLen = view.state.doc.length;
    if (next.length === currentLen && next === view.state.doc.toString()) return;
    suppressEmit = true;
    try {
      view.dispatch({
        changes: { from: 0, to: currentLen, insert: next },
      });
      currentDoc.value = view.state.doc;
      currentState.value = view.state;
    } finally {
      suppressEmit = false;
    }
  },
);

watch(
  () => props.languageId,
  (next) => {
    void applyLanguage(next);
  },
);

watch(
  () => props.tabSize,
  (next) => {
    view?.dispatch({
      effects: tabSizeCompartment.reconfigure([
        EditorState.tabSize.of(next),
        indentUnit.of(" ".repeat(next)),
      ]),
    });
  },
);

watch(
  () => props.minimapOpen,
  (open) => {
    if (open) {
      void nextTick(scheduleSyncScrollMetrics);
    }
  },
);

watch(
  () => props.wordWrap,
  (next) => {
    view?.dispatch({
      effects: wrapCompartment.reconfigure(next ? EditorView.lineWrapping : []),
    });
    scheduleSyncScrollMetrics();
  },
);

watch(
  () => props.fontSize,
  (next) => {
    view?.dispatch({
      effects: fontSizeCompartment.reconfigure(fontSizeExtension(next)),
    });
    scheduleSyncScrollMetrics();
  },
);

watch(
  () => props.readOnly,
  (next) => {
    view?.dispatch({
      effects: readOnlyCompartment.reconfigure(EditorState.readOnly.of(next)),
    });
  },
);

function focus(): void {
  view?.focus();
}

function gotoLine(lineNumber: number, column = 1): void {
  if (!view) return;
  const clampedLine = Math.max(1, Math.min(lineNumber, view.state.doc.lines));
  const line = view.state.doc.line(clampedLine);
  const pos = Math.min(line.to, line.from + Math.max(0, column - 1));
  view.dispatch({
    selection: { anchor: pos },
    effects: EditorView.scrollIntoView(pos, { y: "center" }),
  });
  view.focus();
}

function getSelectedText(): string {
  if (!view) return "";
  const sel = view.state.selection.main;
  return sel.empty ? "" : view.state.sliceDoc(sel.from, sel.to);
}

function selectAllText(): void {
  if (!view) return;
  view.dispatch({
    selection: { anchor: 0, head: view.state.doc.length },
  });
  view.focus();
}

function getScrollTop(): number {
  return view?.scrollDOM.scrollTop ?? 0;
}

function dismissFind(): boolean {
  if (!findOpen.value) return false;
  closeFind();
  return true;
}

defineExpose({
  focus,
  gotoLine,
  openFind,
  closeFind,
  dismissFind,
  getScrollTop,
  getSelectedText,
  selectAllText,
  evictTabState,
  flushContent,
});
</script>

<template>
  <div class="sol-cm-wrapper">
    <div class="sol-cm-stage">
      <div class="sol-cm-editor-pane">
        <!-- VSCode 风格悬浮查找与替换浮层 -->
        <div v-if="findOpen" class="sol-find-widget" role="search" aria-label="文件内查找与替换">
          <button
            type="button"
            class="sol-find-expand"
            :title="replaceExpanded ? '收起替换' : '展开替换'"
            @click="replaceExpanded = !replaceExpanded"
          >
            <PhCaretRight
              class="size-3.5 transition-transform"
              :class="replaceExpanded ? 'rotate-90' : ''"
              aria-hidden="true"
            />
          </button>

          <div class="sol-find-rows">
            <div class="sol-find-row">
              <div class="sol-find-input-box">
                <input
                  ref="findInputRef"
                  v-model="searchText"
                  type="text"
                  class="sol-find-input"
                  placeholder="查找"
                  spellcheck="false"
                  @keydown="onFindKeydown"
                />
                <div class="sol-find-flags">
                  <button
                    type="button"
                    class="sol-find-flag"
                    :class="{ 'is-active': caseSensitive }"
                    title="区分大小写"
                    @click="caseSensitive = !caseSensitive"
                  >
                    Aa
                  </button>
                  <button
                    type="button"
                    class="sol-find-flag"
                    :class="{ 'is-active': wholeWord }"
                    title="全词匹配"
                    @click="wholeWord = !wholeWord"
                  >
                    W
                  </button>
                  <button
                    type="button"
                    class="sol-find-flag"
                    :class="{ 'is-active': useRegexp }"
                    title="使用正则表达式"
                    @click="useRegexp = !useRegexp"
                  >
                    .*
                  </button>
                </div>
              </div>

              <span class="sol-find-count">
                {{ matchLabel }}
              </span>

              <div class="sol-find-actions">
                <button
                  type="button"
                  class="sol-find-btn"
                  title="上一个匹配项 (Shift+Enter)"
                  :disabled="!matchCount"
                  @click="stepFindPrev"
                >
                  <PhArrowUp class="size-3.5" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  class="sol-find-btn"
                  title="下一个匹配项 (Enter)"
                  :disabled="!matchCount"
                  @click="stepFindNext"
                >
                  <PhArrowDown class="size-3.5" aria-hidden="true" />
                </button>
                <button type="button" class="sol-find-btn" title="关闭 (Esc)" @click="closeFind">
                  <PhX class="size-3.5" aria-hidden="true" />
                </button>
              </div>
            </div>

            <div v-if="replaceExpanded" class="sol-find-row">
              <div class="sol-find-input-box">
                <input
                  ref="replaceInputRef"
                  v-model="replaceText"
                  type="text"
                  class="sol-find-input"
                  placeholder="替换"
                  spellcheck="false"
                  @keydown="onReplaceKeydown"
                />
              </div>
              <div class="sol-find-actions">
                <button
                  type="button"
                  class="sol-find-btn"
                  title="替换当前项 (Enter)"
                  :disabled="!matchCount || readOnly"
                  @click="runReplaceNext"
                >
                  <PhArrowsClockwise class="size-3.5" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  class="sol-find-btn"
                  title="全部替换 (⌘/Ctrl+Enter)"
                  :disabled="!matchCount || readOnly"
                  @click="runReplaceAll"
                >
                  <PhRepeat class="size-3.5" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>
        </div>

        <div ref="container" class="sol-cm-host" />

        <!-- Shadcn 风格纵向滚动条（直接驱动 CodeMirror 原生 scrollDOM，零外部重排） -->
        <div
          v-if="vScrollMetrics.visible"
          ref="vScrollTrackRef"
          data-slot="scroll-area-scrollbar"
          data-orientation="vertical"
          class="sol-cm-scrollbar sol-cm-scrollbar-y"
          :class="{ 'is-dragging': draggingAxis === 'y' }"
          @pointerdown.prevent="startScrollbarDrag('y', $event)"
          @pointermove="moveScrollbarDrag('y', $event)"
          @pointerup="endScrollbarDrag"
          @pointercancel="endScrollbarDrag"
          @wheel.prevent="onScrollbarWheel('y', $event)"
        >
          <div
            data-slot="scroll-area-thumb"
            class="sol-cm-scrollbar-thumb"
            :style="{
              height: `${vScrollMetrics.size}px`,
              transform: `translate3d(0, ${vScrollMetrics.offset}px, 0)`,
            }"
          />
        </div>

        <!-- Shadcn 风格横向滚动条（限制在行号右侧的编码区内） -->
        <div
          v-if="hScrollMetrics.visible"
          ref="hScrollTrackRef"
          data-slot="scroll-area-scrollbar"
          data-orientation="horizontal"
          class="sol-cm-scrollbar sol-cm-scrollbar-x"
          :class="{ 'is-dragging': draggingAxis === 'x' }"
          :style="{ left: `${gutterWidth}px` }"
          @pointerdown.prevent="startScrollbarDrag('x', $event)"
          @pointermove="moveScrollbarDrag('x', $event)"
          @pointerup="endScrollbarDrag"
          @pointercancel="endScrollbarDrag"
          @wheel.prevent="onScrollbarWheel('x', $event)"
        >
          <div
            data-slot="scroll-area-thumb"
            class="sol-cm-scrollbar-thumb"
            :style="{
              width: `${hScrollMetrics.size}px`,
              transform: `translate3d(${hScrollMetrics.offset}px, 0, 0)`,
            }"
          />
        </div>
      </div>

      <CodeMinimap
        v-if="props.minimapOpen"
        :doc="currentDoc"
        :editor-state="currentState"
        :highlight-style="solHighlightStyle"
        :language-id="props.languageId"
        :active-line="currentLine"
        :tab-size="props.tabSize"
        :word-wrap="props.wordWrap"
        :scroll-top="scrollTop"
        :scroll-height="scrollHeight"
        :viewport-height="viewportHeight"
        :first-visible-line="firstVisibleLine"
        :last-visible-line="lastVisibleLine"
        @scroll-to="scrollEditorTo"
        @scroll-to-line="scrollEditorToLine"
        @jump-to-line="gotoLine"
        @wheel-scroll="wheelEditorBy"
      />
    </div>
  </div>
</template>
