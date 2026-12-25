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
import { highlightLine, ScrollArea } from "@sol/ui";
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
    minimapOpen?: boolean;
  }>(),
  {
    tabSize: 2,
    wordWrap: true,
    fontSize: 13,
    readOnly: false,
    initialScrollTop: 0,
    outlineOpen: false,
    minimapOpen: true,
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
const minimapWrapRef = ref<HTMLElement | null>(null);
const minimapCanvasRef = ref<HTMLCanvasElement | null>(null);
const vTrackRef = ref<HTMLElement | null>(null);
const hTrackRef = ref<HTMLElement | null>(null);
const findInputRef = ref<HTMLInputElement | null>(null);
const replaceInputRef = ref<HTMLInputElement | null>(null);
const outlineFilterRef = ref<HTMLInputElement | null>(null);

// ---------- 自定义悬浮滚动条（替代原生滚动条，样式与 @sol/ui ScrollArea 对齐） ----------
const SCROLLBAR_SIZE = 6;
const SCROLLBAR_PADDING = 1;
const MIN_THUMB_SIZE = 18;
const SCROLL_HIDE_DELAY = 600;
const vScrollVisible = ref(false);
const vThumbTop = ref(SCROLLBAR_PADDING);
const vThumbHeight = ref(MIN_THUMB_SIZE);
const vDragging = ref(false);
const hScrollVisible = ref(false);
const hTrackLeft = ref(0);
const hThumbLeft = ref(SCROLLBAR_PADDING);
const hThumbWidth = ref(MIN_THUMB_SIZE);
const hDragging = ref(false);
const editorScrolling = ref(false);
let scrollbarRaf: number | null = null;
let scrollPulseTimer: ReturnType<typeof setTimeout> | null = null;
let vDragStartClientY = 0;
let vDragStartScrollTop = 0;
let hDragStartClientX = 0;
let hDragStartScrollLeft = 0;

function syncOverlayScrollbars(): void {
  scrollbarRaf = null;
  const scroller = view?.scrollDOM;
  if (!scroller) {
    vScrollVisible.value = false;
    hScrollVisible.value = false;
    return;
  }

  const maxScrollY = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
  const maxScrollX = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
  const hasV = maxScrollY > 1;
  const hasH = maxScrollX > 1;
  vScrollVisible.value = hasV;
  hScrollVisible.value = hasH;

  if (hasV) {
    const trackH =
      vTrackRef.value?.clientHeight ||
      Math.max(1, scroller.clientHeight - (hasH ? SCROLLBAR_SIZE : 0));
    const usableTrackH = Math.max(1, trackH - SCROLLBAR_PADDING * 2);
    const thumbH = Math.min(
      usableTrackH,
      Math.max(
        MIN_THUMB_SIZE,
        Math.round((scroller.clientHeight / scroller.scrollHeight) * usableTrackH),
      ),
    );
    const maxThumbTop = Math.max(0, usableTrackH - thumbH);
    vThumbHeight.value = thumbH;
    vThumbTop.value =
      SCROLLBAR_PADDING + Math.round((scroller.scrollTop / maxScrollY) * maxThumbTop);
  }

  if (hasH) {
    const gutterWidth = view?.dom.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
    hTrackLeft.value = gutterWidth;
    const trackW =
      hTrackRef.value?.clientWidth ||
      Math.max(1, scroller.clientWidth - gutterWidth - (hasV ? SCROLLBAR_SIZE : 0));
    const usableTrackW = Math.max(1, trackW - SCROLLBAR_PADDING * 2);
    const visibleCodeW = Math.max(1, scroller.clientWidth - gutterWidth);
    const totalCodeW = Math.max(visibleCodeW, scroller.scrollWidth - gutterWidth);
    const thumbW = Math.min(
      usableTrackW,
      Math.max(MIN_THUMB_SIZE, Math.round((visibleCodeW / totalCodeW) * usableTrackW)),
    );
    const maxThumbLeft = Math.max(0, usableTrackW - thumbW);
    hThumbWidth.value = thumbW;
    hThumbLeft.value =
      SCROLLBAR_PADDING + Math.round((scroller.scrollLeft / maxScrollX) * maxThumbLeft);
  }
}

function scheduleScrollbarSync(): void {
  if (scrollbarRaf !== null) return;
  scrollbarRaf = window.requestAnimationFrame(syncOverlayScrollbars);
}

function pulseEditorScrolling(): void {
  editorScrolling.value = true;
  if (scrollPulseTimer) clearTimeout(scrollPulseTimer);
  scrollPulseTimer = setTimeout(() => {
    editorScrolling.value = false;
    scrollPulseTimer = null;
  }, SCROLL_HIDE_DELAY);
}

function onVerticalTrackPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || !view || !vTrackRef.value) return;
  event.preventDefault();
  const scroller = view.scrollDOM;
  const maxScrollY = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
  if (maxScrollY <= 0) return;
  const rect = vTrackRef.value.getBoundingClientRect();
  const localY = event.clientY - rect.top;
  const insideThumb = localY >= vThumbTop.value && localY <= vThumbTop.value + vThumbHeight.value;
  if (!insideThumb) {
    const usableTrackH = Math.max(1, rect.height - SCROLLBAR_PADDING * 2);
    const maxThumbTop = Math.max(1, usableTrackH - vThumbHeight.value);
    const targetTop = Math.max(
      0,
      Math.min(maxThumbTop, localY - SCROLLBAR_PADDING - vThumbHeight.value / 2),
    );
    scroller.scrollTop = (targetTop / maxThumbTop) * maxScrollY;
    syncOverlayScrollbars();
  }
  vDragging.value = true;
  vDragStartClientY = event.clientY;
  vDragStartScrollTop = scroller.scrollTop;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);
}

function onVerticalTrackPointerMove(event: PointerEvent): void {
  if (!vDragging.value || !view || !vTrackRef.value) return;
  const scroller = view.scrollDOM;
  const maxScrollY = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
  const usableTrackH = Math.max(1, vTrackRef.value.clientHeight - SCROLLBAR_PADDING * 2);
  const maxThumbTop = Math.max(1, usableTrackH - vThumbHeight.value);
  if (maxScrollY <= 0) return;
  const deltaY = event.clientY - vDragStartClientY;
  scroller.scrollTop = Math.max(
    0,
    Math.min(maxScrollY, vDragStartScrollTop + (deltaY / maxThumbTop) * maxScrollY),
  );
  syncOverlayScrollbars();
}

function onVerticalTrackPointerUp(): void {
  vDragging.value = false;
}

function onHorizontalTrackPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || !view || !hTrackRef.value) return;
  event.preventDefault();
  const scroller = view.scrollDOM;
  const maxScrollX = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
  if (maxScrollX <= 0) return;
  const rect = hTrackRef.value.getBoundingClientRect();
  const localX = event.clientX - rect.left;
  const insideThumb = localX >= hThumbLeft.value && localX <= hThumbLeft.value + hThumbWidth.value;
  if (!insideThumb) {
    const usableTrackW = Math.max(1, rect.width - SCROLLBAR_PADDING * 2);
    const maxThumbLeft = Math.max(1, usableTrackW - hThumbWidth.value);
    const targetLeft = Math.max(
      0,
      Math.min(maxThumbLeft, localX - SCROLLBAR_PADDING - hThumbWidth.value / 2),
    );
    scroller.scrollLeft = (targetLeft / maxThumbLeft) * maxScrollX;
    syncOverlayScrollbars();
  }
  hDragging.value = true;
  hDragStartClientX = event.clientX;
  hDragStartScrollLeft = scroller.scrollLeft;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);
}

function onHorizontalTrackPointerMove(event: PointerEvent): void {
  if (!hDragging.value || !view || !hTrackRef.value) return;
  const scroller = view.scrollDOM;
  const maxScrollX = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
  const usableTrackW = Math.max(1, hTrackRef.value.clientWidth - SCROLLBAR_PADDING * 2);
  const maxThumbLeft = Math.max(1, usableTrackW - hThumbWidth.value);
  if (maxScrollX <= 0) return;
  const deltaX = event.clientX - hDragStartClientX;
  scroller.scrollLeft = Math.max(
    0,
    Math.min(maxScrollX, hDragStartScrollLeft + (deltaX / maxThumbLeft) * maxScrollX),
  );
  syncOverlayScrollbars();
}

function onHorizontalTrackPointerUp(): void {
  hDragging.value = false;
}

// ---------- VSCode 风格右侧代码 Minimap（含高亮行与精准悬停预览） ----------
const MINIMAP_PITCH = 3.6;
const MINIMAP_BAR_H = 1.8;
const MINIMAP_PAD_X = 7;
const MINIMAP_PAD_Y = 0;
const MINIMAP_PREVIEW_RADIUS = 4;
const minimapDragging = ref(false);
const minimapSliderTop = ref(0);
const minimapSliderHeight = ref(28);
const minimapHoverLine = ref<number | null>(null);
const minimapHoverBandTop = ref(0);
const minimapPreviewTop = ref(8);
let minimapDragOffset = 0;
let minimapDownClientY = 0;
let minimapDownLine: number | null = null;
let minimapDidDrag = false;
let minimapClickedOutside = false;
let minimapRaf: number | null = null;
let minimapResizeObserver: ResizeObserver | null = null;
let minimapThemeObserver: MutationObserver | null = null;
let minimapScrollListener: (() => void) | null = null;

interface MinimapPreviewRow {
  line: number;
  html: string;
  isFocus: boolean;
}

const minimapPreviewData = computed(() => {
  const focusLine = minimapHoverLine.value;
  if (focusLine === null || minimapDragging.value || !props.minimapOpen) return null;
  const lines = props.modelValue.split("\n");
  const total = Math.max(1, lines.length);
  const clamped = Math.max(1, Math.min(total, focusLine));
  const from = Math.max(1, clamped - MINIMAP_PREVIEW_RADIUS);
  const to = Math.min(total, from + MINIMAP_PREVIEW_RADIUS * 2);
  const adjustedFrom = Math.max(1, to - MINIMAP_PREVIEW_RADIUS * 2);
  const rows: MinimapPreviewRow[] = [];
  for (let lineNo = adjustedFrom; lineNo <= to; lineNo += 1) {
    const raw = lines[lineNo - 1] ?? "";
    rows.push({
      line: lineNo,
      html: raw ? highlightLine(raw, props.languageId) : " ",
      isFocus: lineNo === clamped,
    });
  }
  const symIdx = findActiveSymbolIndex(outlineSymbols.value, clamped);
  const symbolName = symIdx >= 0 ? outlineSymbols.value[symIdx]!.name : "";
  return {
    from: adjustedFrom,
    to,
    symbolName,
    rows,
  };
});

function computeMinimapMetrics(height: number) {
  const scroller = view?.scrollDOM;
  const totalLines = view?.state.doc.lines ?? 1;
  const usableH = Math.max(1, height - MINIMAP_PAD_Y * 2);
  const contentH = totalLines * MINIMAP_PITCH;
  const maxEditorScroll = scroller ? Math.max(0, scroller.scrollHeight - scroller.clientHeight) : 0;
  const scrollRatio = scroller && maxEditorScroll > 0 ? scroller.scrollTop / maxEditorScroll : 0;
  const maxMapOffset = Math.max(0, contentH - usableH);
  const mapOffsetY = scrollRatio * maxMapOffset;
  return { totalLines, usableH, contentH, maxEditorScroll, scrollRatio, mapOffsetY };
}

function classifyMinimapLine(
  trimmed: string,
  lang: string,
): "comment" | "heading" | "keyword" | "string" | "code" {
  if (!trimmed) return "code";
  if (
    trimmed.startsWith("//") ||
    trimmed.startsWith("/*") ||
    trimmed.startsWith("* ") ||
    trimmed.startsWith("*/") ||
    trimmed.startsWith("<!--") ||
    (lang === "sql" && trimmed.startsWith("--")) ||
    ((lang === "python" || lang === "shell" || lang === "yaml" || lang === "toml") &&
      trimmed.startsWith("#"))
  ) {
    return "comment";
  }
  if (lang === "markdown" && /^#{1,6}\s/.test(trimmed)) return "heading";
  if (
    /^(?:export\s+|import\s+|async\s+|function\s+|class\s+|interface\s+|type\s+|const\s+|let\s+|var\s+|return\b|def\s+|fn\s+|pub\s+|struct\s+|enum\s+|impl\s+|SELECT\b|FROM\b|CREATE\b)/i.test(
      trimmed,
    )
  ) {
    return "keyword";
  }
  if (
    trimmed.startsWith('"') ||
    trimmed.startsWith("'") ||
    trimmed.startsWith("`") ||
    /^"[^"]+"\s*:/.test(trimmed)
  ) {
    return "string";
  }
  return "code";
}

function drawMinimap(): void {
  minimapRaf = null;
  if (!props.minimapOpen || !view) return;
  const wrap = minimapWrapRef.value;
  const canvas = minimapCanvasRef.value;
  if (!wrap || !canvas) return;

  const width = wrap.clientWidth;
  const height = wrap.clientHeight;
  if (width <= 0 || height <= 0) return;

  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const targetW = Math.round(width * dpr);
  const targetH = Math.round(height * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);

  const scroller = view.scrollDOM;
  const { totalLines, usableH, contentH, scrollRatio, mapOffsetY } = computeMinimapMetrics(height);

  const visibleRatio =
    scroller.scrollHeight > 0 ? Math.min(1, scroller.clientHeight / scroller.scrollHeight) : 1;
  const drawnContentH = Math.min(contentH, usableH);
  const rawSliderH = Math.max(24, Math.round(drawnContentH * visibleRatio));
  const sliderH = Math.min(usableH, rawSliderH);
  const maxSliderTravel = Math.max(0, drawnContentH - sliderH);
  minimapSliderHeight.value = sliderH;
  minimapSliderTop.value = MINIMAP_PAD_Y + Math.round(scrollRatio * maxSliderTravel);

  const startLine = Math.max(1, Math.floor(mapOffsetY / MINIMAP_PITCH) + 1);
  const visibleLineSlots = Math.ceil(usableH / MINIMAP_PITCH) + 2;
  const endLine = Math.min(totalLines, startLine + visibleLineSlots);

  const isDark = document.documentElement.classList.contains("dark");
  const palette = isDark
    ? {
        comment: "rgba(161, 161, 170, 0.28)",
        heading: "rgba(96, 165, 250, 0.72)",
        keyword: "rgba(192, 132, 252, 0.56)",
        string: "rgba(74, 222, 128, 0.46)",
        code: "rgba(228, 228, 231, 0.34)",
        cursor: "rgba(96, 165, 250, 0.65)",
      }
    : {
        comment: "rgba(113, 113, 122, 0.28)",
        heading: "rgba(37, 99, 235, 0.64)",
        keyword: "rgba(126, 34, 206, 0.48)",
        string: "rgba(21, 128, 61, 0.42)",
        code: "rgba(24, 24, 27, 0.28)",
        cursor: "rgba(37, 99, 235, 0.55)",
      };

  // 绘制当前活动行定位线
  const activeY = MINIMAP_PAD_Y + (currentLine.value - 1) * MINIMAP_PITCH - mapOffsetY;
  if (
    activeY >= MINIMAP_PAD_Y - MINIMAP_PITCH &&
    activeY <= height - MINIMAP_PAD_Y + MINIMAP_PITCH
  ) {
    ctx.fillStyle = palette.cursor;
    ctx.fillRect(0, activeY, width, MINIMAP_BAR_H);
  }

  const maxBarW = Math.max(8, width - MINIMAP_PAD_X * 2);
  const charW = 0.85;
  const lang = props.languageId;

  for (let lineNo = startLine; lineNo <= endLine; lineNo += 1) {
    const text = view.state.doc.line(lineNo).text;
    if (!text) continue;
    const trimmed = text.trim();
    if (!trimmed) continue;

    let indentCols = 0;
    for (let i = 0; i < text.length; i += 1) {
      const ch = text[i];
      if (ch === " ") indentCols += 1;
      else if (ch === "\t") indentCols += props.tabSize;
      else break;
    }

    const y = MINIMAP_PAD_Y + (lineNo - 1) * MINIMAP_PITCH - mapOffsetY;
    if (y + MINIMAP_BAR_H < MINIMAP_PAD_Y - 2 || y > height - MINIMAP_PAD_Y + 2) continue;

    const x = MINIMAP_PAD_X + Math.min(maxBarW - 4, indentCols * charW);
    const barW = Math.max(3, Math.min(maxBarW - (x - MINIMAP_PAD_X), trimmed.length * charW));
    const kind = classifyMinimapLine(trimmed, lang);
    ctx.fillStyle = palette[kind];
    ctx.fillRect(x, y, barW, MINIMAP_BAR_H);
  }
}

function scheduleMinimapDraw(): void {
  if (!props.minimapOpen) return;
  if (minimapRaf !== null) return;
  minimapRaf = window.requestAnimationFrame(drawMinimap);
}

function lineFromMinimapY(
  clientY: number,
): { line: number; bandTop: number; previewTop: number } | null {
  if (!view || !minimapWrapRef.value) return null;
  const rect = minimapWrapRef.value.getBoundingClientRect();
  const { totalLines, mapOffsetY } = computeMinimapMetrics(rect.height);
  const localY = Math.max(0, Math.min(rect.height, clientY - rect.top));
  const rawLine = Math.floor((localY - MINIMAP_PAD_Y + mapOffsetY) / MINIMAP_PITCH) + 1;
  const line = Math.max(1, Math.min(totalLines, rawLine));
  const bandTop = MINIMAP_PAD_Y + (line - 1) * MINIMAP_PITCH - mapOffsetY;
  const previewApproxHeight = 228;
  const previewTop = Math.max(
    8,
    Math.min(rect.height - previewApproxHeight - 8, localY - previewApproxHeight / 2),
  );
  return { line, bandTop, previewTop };
}

function jumpToMinimapLine(lineNumber: number): void {
  if (!view) return;
  const clamped = Math.max(1, Math.min(view.state.doc.lines, lineNumber));
  const line = view.state.doc.line(clamped);
  view.dispatch({
    selection: { anchor: line.from },
    effects: EditorView.scrollIntoView(line.from, { y: "center" }),
  });
  view.focus();
  scheduleMinimapDraw();
  scheduleScrollbarSync();
}

function scrollEditorBySliderTop(targetSliderTop: number): void {
  if (!view || !minimapWrapRef.value) return;
  const rect = minimapWrapRef.value.getBoundingClientRect();
  const scroller = view.scrollDOM;
  const { usableH, contentH, maxEditorScroll } = computeMinimapMetrics(rect.height);
  if (maxEditorScroll <= 0) return;
  const drawnH = Math.min(contentH, usableH);
  const sliderH = minimapSliderHeight.value;
  const maxTravel = Math.max(1, drawnH - sliderH);
  const ratio = Math.max(0, Math.min(1, (targetSliderTop - MINIMAP_PAD_Y) / maxTravel));
  scroller.scrollTop = ratio * maxEditorScroll;
  scheduleMinimapDraw();
  scheduleScrollbarSync();
}

function onMinimapPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || !minimapWrapRef.value) return;
  event.preventDefault();
  const rect = minimapWrapRef.value.getBoundingClientRect();
  const localY = event.clientY - rect.top;
  const insideSlider =
    localY >= minimapSliderTop.value &&
    localY <= minimapSliderTop.value + minimapSliderHeight.value;
  const hit = lineFromMinimapY(event.clientY);

  minimapDragging.value = true;
  minimapDidDrag = false;
  minimapDownClientY = event.clientY;
  minimapDownLine = hit?.line ?? null;
  minimapClickedOutside = !insideSlider;
  minimapHoverLine.value = null;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);

  if (insideSlider) {
    minimapDragOffset = localY - minimapSliderTop.value;
  } else {
    // 精准跳转到当前悬停预览对应的行并将光标聚焦到该行
    if (hit) jumpToMinimapLine(hit.line);
    minimapDragOffset = minimapSliderHeight.value / 2;
  }
}

function onMinimapPointerMove(event: PointerEvent): void {
  if (minimapDragging.value && minimapWrapRef.value) {
    if (!minimapDidDrag && Math.abs(event.clientY - minimapDownClientY) < 3) {
      return;
    }
    minimapDidDrag = true;
    const rect = minimapWrapRef.value.getBoundingClientRect();
    const localY = event.clientY - rect.top;
    scrollEditorBySliderTop(localY - minimapDragOffset);
    return;
  }
  const hit = lineFromMinimapY(event.clientY);
  if (!hit) {
    minimapHoverLine.value = null;
    return;
  }
  minimapHoverLine.value = hit.line;
  minimapHoverBandTop.value = hit.bandTop;
  minimapPreviewTop.value = hit.previewTop;
}

function onMinimapPointerUp(): void {
  const wasDragging = minimapDragging.value;
  const didDrag = minimapDidDrag;
  const targetLine = minimapDownLine;
  const clickedOutside = minimapClickedOutside;
  minimapDragging.value = false;
  minimapDidDrag = false;
  minimapDownLine = null;
  minimapClickedOutside = false;
  if (!wasDragging) return;
  if (!didDrag && targetLine !== null) {
    if (!clickedOutside) {
      jumpToMinimapLine(targetLine);
    } else {
      view?.focus();
    }
  }
}

function onMinimapPointerLeave(): void {
  if (!minimapDragging.value) {
    minimapHoverLine.value = null;
  }
}

function onMinimapWheel(event: WheelEvent): void {
  if (!view) return;
  view.scrollDOM.scrollTop += event.deltaY;
  scheduleMinimapDraw();
}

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
    padding: "0",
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
    width: "16px",
  },
  ".cm-foldGutter .cm-gutterElement": {
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    width: "16px",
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
          span.className = "sol-fold-chevron";
          span.dataset.folded = open ? "false" : "true";
          span.innerHTML =
            '<svg viewBox="0 0 16 16" width="11" height="11" aria-hidden="true"><path d="M5.5 3.5L10.5 8l-5 4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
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
        if (
          update.docChanged ||
          update.selectionSet ||
          update.viewportChanged ||
          update.geometryChanged
        ) {
          scheduleMinimapDraw();
          scheduleScrollbarSync();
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
  minimapScrollListener = () => {
    pulseEditorScrolling();
    scheduleMinimapDraw();
    scheduleScrollbarSync();
  };
  view.scrollDOM.addEventListener("scroll", minimapScrollListener, { passive: true });
  minimapResizeObserver = new ResizeObserver(() => {
    scheduleMinimapDraw();
    scheduleScrollbarSync();
  });
  minimapResizeObserver.observe(container.value);
  minimapResizeObserver.observe(view.contentDOM);
  minimapThemeObserver = new MutationObserver(() => scheduleMinimapDraw());
  minimapThemeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["class"],
  });
  scheduleMinimapDraw();
  scheduleScrollbarSync();
  document.addEventListener("selectionchange", handleGlobalSelectionChange);
  window.addEventListener("mouseup", handleGlobalMouseup, true);
});

onBeforeUnmount(() => {
  document.removeEventListener("selectionchange", handleGlobalSelectionChange);
  window.removeEventListener("mouseup", handleGlobalMouseup, true);
  if (minimapRaf !== null) {
    window.cancelAnimationFrame(minimapRaf);
    minimapRaf = null;
  }
  if (scrollbarRaf !== null) {
    window.cancelAnimationFrame(scrollbarRaf);
    scrollbarRaf = null;
  }
  if (scrollPulseTimer) {
    clearTimeout(scrollPulseTimer);
    scrollPulseTimer = null;
  }
  if (view && minimapScrollListener) {
    view.scrollDOM.removeEventListener("scroll", minimapScrollListener);
  }
  minimapResizeObserver?.disconnect();
  minimapThemeObserver?.disconnect();
  clearRightClickGuard();
  view?.destroy();
  view = null;
});

watch(
  () => [props.minimapOpen, props.languageId, props.tabSize, props.wordWrap, props.fontSize],
  () => {
    void nextTick(() => {
      scheduleMinimapDraw();
      scheduleScrollbarSync();
    });
  },
);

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
    scheduleMinimapDraw();
    scheduleScrollbarSync();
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
    <div
      v-if="findOpen"
      class="sol-find-widget"
      :class="{ 'has-minimap': minimapOpen }"
      role="search"
      aria-label="文件内查找与替换"
    >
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
      :class="{ 'is-below-find': findOpen, 'has-minimap': minimapOpen }"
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

      <ScrollArea class="min-h-0 flex-auto">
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
      </ScrollArea>
    </div>

    <div class="sol-cm-stage">
      <div
        class="sol-cm-host-wrap"
        :class="{ 'is-scrolling': editorScrolling || vDragging || hDragging }"
      >
        <div ref="container" class="sol-cm-host" />
        <div
          v-if="vScrollVisible"
          ref="vTrackRef"
          class="sol-cm-scrollbar sol-cm-scrollbar-y"
          :class="{ 'has-both': hScrollVisible, 'is-dragging': vDragging }"
          aria-hidden="true"
          @pointerdown="onVerticalTrackPointerDown"
          @pointermove="onVerticalTrackPointerMove"
          @pointerup="onVerticalTrackPointerUp"
          @pointercancel="onVerticalTrackPointerUp"
        >
          <div
            class="sol-cm-scrollbar-thumb"
            :style="{ top: `${vThumbTop}px`, height: `${vThumbHeight}px` }"
          />
        </div>
        <div
          v-if="hScrollVisible"
          ref="hTrackRef"
          class="sol-cm-scrollbar sol-cm-scrollbar-x"
          :class="{ 'has-both': vScrollVisible, 'is-dragging': hDragging }"
          :style="{ left: `${hTrackLeft}px` }"
          aria-hidden="true"
          @pointerdown="onHorizontalTrackPointerDown"
          @pointermove="onHorizontalTrackPointerMove"
          @pointerup="onHorizontalTrackPointerUp"
          @pointercancel="onHorizontalTrackPointerUp"
        >
          <div
            class="sol-cm-scrollbar-thumb"
            :style="{ left: `${hThumbLeft}px`, width: `${hThumbWidth}px` }"
          />
        </div>
      </div>
      <div
        v-if="minimapOpen"
        ref="minimapWrapRef"
        class="sol-minimap"
        aria-hidden="true"
        @pointerdown="onMinimapPointerDown"
        @pointermove="onMinimapPointerMove"
        @pointerup="onMinimapPointerUp"
        @pointercancel="onMinimapPointerUp"
        @pointerleave="onMinimapPointerLeave"
        @wheel.prevent="onMinimapWheel"
      >
        <canvas ref="minimapCanvasRef" class="sol-minimap-canvas" />
        <div
          v-if="minimapHoverLine !== null && !minimapDragging"
          class="sol-minimap-hover-band"
          :style="{ top: `${minimapHoverBandTop - 3}px` }"
        />
        <div
          class="sol-minimap-slider"
          :class="{ 'is-dragging': minimapDragging }"
          :style="{ top: `${minimapSliderTop}px`, height: `${minimapSliderHeight}px` }"
        />
      </div>
    </div>

    <!-- Minimap 悬停代码预览浮层 -->
    <div
      v-if="minimapPreviewData"
      class="sol-minimap-preview"
      :style="{ top: `${minimapPreviewTop}px` }"
      aria-hidden="true"
    >
      <div class="sol-minimap-preview-head">
        <span class="tabular-nums">
          第 {{ minimapPreviewData.from }}–{{ minimapPreviewData.to }} 行
        </span>
        <span v-if="minimapPreviewData.symbolName" class="truncate opacity-80">
          {{ minimapPreviewData.symbolName }}
        </span>
      </div>
      <div class="sol-minimap-preview-body">
        <div
          v-for="row in minimapPreviewData.rows"
          :key="row.line"
          class="sol-minimap-preview-row"
          :class="{ 'is-focus': row.isFocus }"
        >
          <span class="sol-minimap-preview-ln">{{ row.line }}</span>
          <span class="sol-minimap-preview-code" v-html="row.html" />
        </div>
      </div>
    </div>
  </div>
</template>
