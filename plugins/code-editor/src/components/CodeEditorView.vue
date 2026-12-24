<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { Compartment, EditorState, type EditorSelection } from "@codemirror/state";
import {
  EditorView,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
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
  PhListBullets,
  PhMagnifyingGlass,
  PhRepeat,
  PhX,
} from "@phosphor-icons/vue";
import { loadLanguageExtension } from "../lib/languages.js";
import {
  extractOutline,
  findActiveSymbolIndex,
  type OutlineSymbol,
  type OutlineSymbolKind,
} from "../lib/outline.js";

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
    outlineOpen?: boolean;
  }>(),
  {
    tabSize: 2,
    wordWrap: true,
    fontSize: 13,
    readOnly: false,
    initialScrollTop: 0,
    outlineOpen: false,
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
  "update:outlineOpen": [value: boolean];
  cursorChange: [snapshot: CursorSnapshot];
  save: [];
  editorContextMenu: [event: MouseEvent];
}>();

const container = ref<HTMLElement | null>(null);
const findInputRef = ref<HTMLInputElement | null>(null);
const replaceInputRef = ref<HTMLInputElement | null>(null);
const outlineFilterRef = ref<HTMLInputElement | null>(null);

// ---------- VSCode 风格悬浮查找替换状态 ----------
const findOpen = ref(false);
const replaceExpanded = ref(false);
const searchText = ref("");
const replaceText = ref("");
const caseSensitive = ref(false);
const wholeWord = ref(false);
const useRegexp = ref(false);
const matchCount = ref(0);
const activeMatchIndex = ref(0);
const invalidRegexp = ref(false);

// ---------- VSCode 风格悬浮大纲状态 ----------
const currentLine = ref(1);
const outlineFilter = ref("");
const outlineSymbols = computed<OutlineSymbol[]>(() =>
  extractOutline(props.modelValue, props.languageId),
);
const filteredOutline = computed(() => {
  const q = outlineFilter.value.trim().toLowerCase();
  if (!q) return outlineSymbols.value;
  return outlineSymbols.value.filter(
    (s) => s.name.toLowerCase().includes(q) || (s.detail?.toLowerCase().includes(q) ?? false),
  );
});
const activeSymbolLine = computed(() => {
  const idx = findActiveSymbolIndex(outlineSymbols.value, currentLine.value);
  return idx >= 0 ? outlineSymbols.value[idx]!.line : -1;
});

function symbolBadge(kind: OutlineSymbolKind): { text: string; color: string } {
  switch (kind) {
    case "function":
      return { text: "f", color: "#a855f7" };
    case "class":
      return { text: "C", color: "#f59e0b" };
    case "interface":
      return { text: "I", color: "#38bdf8" };
    case "struct":
      return { text: "S", color: "#fb923c" };
    case "heading":
      return { text: "H", color: "#60a5fa" };
    case "key":
      return { text: "K", color: "#34d399" };
    case "tag":
      return { text: "<>", color: "#f472b6" };
    default:
      return { text: "§", color: "#94a3b8" };
  }
}

watch(
  () => props.outlineOpen,
  (isOpen) => {
    if (isOpen) {
      outlineFilter.value = "";
      void nextTick(() => outlineFilterRef.value?.focus());
    }
  },
);

const matchLabel = computed(() => {
  if (!searchText.value) return "无结果";
  if (invalidRegexp.value) return "正则无效";
  if (matchCount.value === 0) return "无结果";
  if (activeMatchIndex.value > 0) {
    return `第 ${activeMatchIndex.value} 项，共 ${matchCount.value} 项`;
  }
  return `共 ${matchCount.value} 项`;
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
    borderRadius: "2px",
  },
  ".cm-searchMatch.cm-searchMatch-selected": {
    backgroundColor: "var(--editor-search-selected)",
    outline: "1px solid var(--focus-border)",
    borderRadius: "2px",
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
    activeMatchIndex.value = 0;
    invalidRegexp.value = false;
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
  const sel = view.state.selection.main;
  const cursor = query.getCursor(view.state.doc);
  let total = 0;
  let active = 0;
  let step = cursor.next();
  while (!step.done) {
    total += 1;
    if (step.value.from === sel.from && step.value.to === sel.to) {
      active = total;
    } else if (active === 0 && step.value.from >= sel.from && step.value.to <= sel.to) {
      active = total;
    }
    if (total >= 9999) break;
    step = cursor.next();
  }
  matchCount.value = total;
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
  if (findOpen.value) syncSearchQuery(true);
});

watch(replaceText, () => {
  if (findOpen.value) syncSearchQuery(false);
});

async function applyLanguage(languageId: string): Promise<void> {
  const token = ++languageRequestToken;
  const support = await loadLanguageExtension(languageId);
  if (token !== languageRequestToken || !view) return;
  view.dispatch({
    effects: languageCompartment.reconfigure(support ?? []),
  });
}

function createEditorState(doc: string): EditorState {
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
      highlightSelectionMatches(),
      search(),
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
      languageCompartment.of([]),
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
        if (update.docChanged && !suppressEmit) {
          emit("update:modelValue", update.state.doc.toString());
        }
        if (update.selectionSet || update.docChanged) {
          emitCursor(update.state);
          if (findOpen.value) recomputeMatchStats();
        }
      }),
    ],
  });
}

onMounted(() => {
  if (!container.value) return;
  view = new EditorView({
    state: createEditorState(props.modelValue),
    parent: container.value,
  });
  emitCursor(view.state);
  if (props.initialScrollTop > 0) {
    view.scrollDOM.scrollTop = props.initialScrollTop;
  }
  void applyLanguage(props.languageId);
  document.addEventListener("selectionchange", handleGlobalSelectionChange);
  window.addEventListener("mouseup", handleGlobalMouseup, true);
});

onBeforeUnmount(() => {
  document.removeEventListener("selectionchange", handleGlobalSelectionChange);
  window.removeEventListener("mouseup", handleGlobalMouseup, true);
  clearRightClickGuard();
  view?.destroy();
  view = null;
});

watch(
  () => props.tabId,
  () => {
    if (!view) return;
    suppressEmit = true;
    try {
      view.setState(createEditorState(props.modelValue));
      view.scrollDOM.scrollTop = props.initialScrollTop;
      emitCursor(view.state);
    } finally {
      suppressEmit = false;
    }
    if (findOpen.value) syncSearchQuery(false);
    void applyLanguage(props.languageId);
  },
);

watch(
  () => props.modelValue,
  (next) => {
    if (!view) return;
    const current = view.state.doc.toString();
    if (next === current) return;
    suppressEmit = true;
    try {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: next },
      });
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
  () => props.wordWrap,
  (next) => {
    view?.dispatch({
      effects: wrapCompartment.reconfigure(next ? EditorView.lineWrapping : []),
    });
  },
);

watch(
  () => props.fontSize,
  (next) => {
    view?.dispatch({
      effects: fontSizeCompartment.reconfigure(fontSizeExtension(next)),
    });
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
});
</script>

<template>
  <div class="sol-cm-wrapper">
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
          <div class="sol-find-input-box" :class="{ 'is-error': invalidRegexp }">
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

          <span
            class="sol-find-count"
            :class="{ 'is-empty': Boolean(searchText) && (matchCount === 0 || invalidRegexp) }"
          >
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

    <!-- VSCode 风格悬浮大纲面板 -->
    <div
      v-if="outlineOpen"
      class="sol-outline-float"
      :class="{ 'is-below-find': findOpen }"
      role="complementary"
      aria-label="文档与代码大纲"
    >
      <div class="sol-outline-head">
        <div class="flex items-center gap-1.5 text-xs font-medium text-foreground">
          <PhListBullets class="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>大纲</span>
          <span class="text-[11px] font-normal text-muted-foreground tabular-nums">
            {{ outlineSymbols.length }}
          </span>
        </div>
        <button
          type="button"
          class="sol-find-btn"
          title="关闭大纲 (Esc)"
          @click="emit('update:outlineOpen', false)"
        >
          <PhX class="size-3.5" aria-hidden="true" />
        </button>
      </div>

      <div class="sol-outline-search">
        <PhMagnifyingGlass class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <input
          ref="outlineFilterRef"
          v-model="outlineFilter"
          type="text"
          class="sol-lang-search-input"
          placeholder="筛选符号 / 标题 / 键名…"
          spellcheck="false"
          @keydown.escape.prevent.stop="emit('update:outlineOpen', false)"
        />
      </div>

      <div class="sol-outline-list">
        <button
          v-for="sym in filteredOutline"
          :key="`${sym.line}-${sym.name}`"
          type="button"
          class="sol-outline-item"
          :class="{ 'is-active': sym.line === activeSymbolLine }"
          :style="{ paddingLeft: `${8 + sym.depth * 12}px` }"
          :title="`${sym.name} (第 ${sym.line} 行)`"
          @click="gotoLine(sym.line)"
        >
          <span class="sol-outline-badge" :style="{ color: symbolBadge(sym.kind).color }">
            {{ symbolBadge(sym.kind).text }}
          </span>
          <span class="min-w-0 flex-1 truncate">{{ sym.name }}</span>
          <span class="sol-outline-line">{{ sym.line }}</span>
        </button>
        <div v-if="!filteredOutline.length" class="sol-palette-empty py-6">
          {{ outlineSymbols.length ? "无匹配符号" : "当前文档暂无大纲结构" }}
        </div>
      </div>
    </div>

    <div ref="container" class="sol-cm-host" />
  </div>
</template>
