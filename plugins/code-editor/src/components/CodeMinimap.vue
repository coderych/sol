<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { EditorState, Text } from "@codemirror/state";
import { syntaxTree, type HighlightStyle } from "@codemirror/language";
import { highlightTree } from "@lezer/highlight";
import {
  MINIMAP_LINE_HEIGHT,
  MINIMAP_LINE_PITCH,
  MINIMAP_MAX_COLS,
  computeMinimapMetrics,
  highlightPreviewLine,
  tokenizeMinimapLine,
  yToEditorScrollTop,
  yToMinimapLine,
  type HighlightSegment,
  type MinimapToken,
  type MinimapTokenKind,
} from "../lib/minimap.js";

const props = withDefaults(
  defineProps<{
    doc: Text | null;
    editorState?: EditorState | null;
    highlightStyle?: HighlightStyle | null;
    languageId: string;
    activeLine: number;
    tabSize?: number;
    wordWrap?: boolean;
    scrollTop: number;
    scrollHeight: number;
    viewportHeight: number;
    firstVisibleLine?: number;
    lastVisibleLine?: number;
  }>(),
  {
    editorState: null,
    highlightStyle: null,
    tabSize: 2,
    wordWrap: true,
    firstVisibleLine: undefined,
    lastVisibleLine: undefined,
  },
);

const emit = defineEmits<{
  scrollTo: [scrollTop: number];
  scrollToLine: [line: number];
  jumpToLine: [line: number];
  wheelScroll: [deltaY: number];
}>();

const rootRef = ref<HTMLElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const canvasWidth = ref(88);
const canvasHeight = ref(0);
const isDark = ref(false);
const hovering = ref(false);
const dragging = ref(false);
const hoverY = ref<number | null>(null);

let dragMode: "" | "slider" | "pending" = "";
let pointerDownY = 0;
let dragAnchorRatio = 0.5;
let rafId: number | null = null;
let resizeObserver: ResizeObserver | null = null;
let themeObserver: MutationObserver | null = null;

// 按 (languageId, tabSize) 缓存行级 token，滚动时免重复扫描
const TOKEN_CACHE_MAX = 1200;
const tokenCache = new Map<string, MinimapToken[]>();
let tokenCacheLang = "";
let tokenCacheTabSize = 2;

function getLineTokens(text: string): MinimapToken[] {
  if (tokenCacheLang !== props.languageId || tokenCacheTabSize !== props.tabSize) {
    tokenCache.clear();
    tokenCacheLang = props.languageId;
    tokenCacheTabSize = props.tabSize;
  }
  const key = text.length > MINIMAP_MAX_COLS * 2 ? text.slice(0, MINIMAP_MAX_COLS * 2) : text;
  const hit = tokenCache.get(key);
  if (hit) return hit;
  const tokens = tokenizeMinimapLine(key, props.languageId, props.tabSize);
  if (tokenCache.size >= TOKEN_CACHE_MAX) {
    tokenCache.clear();
  }
  tokenCache.set(key, tokens);
  return tokens;
}

interface VisualMinimapRow {
  lineNum: number;
  text: string;
}

const SMALL_DOC_WRAP_THRESHOLD = 24;
const MAX_WRAPPED_ROWS_PER_LINE = 48;

const docLineCount = computed(() => props.doc?.lines ?? 0);

// 仅当文档行数极少且开启自动换行（例如压缩后的单行大 JSON）时，展开少量视觉折行；
// 大文件直接按 CodeMirror Text B-tree O(log N) 按需读取可见行，彻底避免全量 split 与数组分配。
const smallWrappedRows = computed<VisualMinimapRow[] | null>(() => {
  const doc = props.doc;
  if (!doc || !props.wordWrap || doc.lines > SMALL_DOC_WRAP_THRESHOLD) return null;
  let hasLongLine = false;
  for (let i = 1; i <= doc.lines; i += 1) {
    if (doc.line(i).length > MINIMAP_MAX_COLS) {
      hasLongLine = true;
      break;
    }
  }
  if (!hasLongLine) return null;
  const rows: VisualMinimapRow[] = [];
  for (let i = 1; i <= doc.lines; i += 1) {
    const line = doc.line(i);
    if (line.length <= MINIMAP_MAX_COLS) {
      rows.push({ lineNum: i, text: line.text });
      continue;
    }
    const maxChars = MAX_WRAPPED_ROWS_PER_LINE * MINIMAP_MAX_COLS;
    const sliced =
      line.length > maxChars ? doc.sliceString(line.from, line.from + maxChars) : line.text;
    const chunks = Math.min(MAX_WRAPPED_ROWS_PER_LINE, Math.ceil(sliced.length / MINIMAP_MAX_COLS));
    for (let c = 0; c < chunks; c += 1) {
      rows.push({
        lineNum: i,
        text: sliced.slice(c * MINIMAP_MAX_COLS, (c + 1) * MINIMAP_MAX_COLS),
      });
    }
  }
  return rows;
});

const totalVisualRows = computed(() =>
  smallWrappedRows.value ? smallWrappedRows.value.length : Math.max(1, docLineCount.value),
);

function getVisualRow(rowNum: number): VisualMinimapRow | null {
  const wrapped = smallWrappedRows.value;
  if (wrapped) return wrapped[rowNum - 1] ?? null;
  const doc = props.doc;
  if (!doc || rowNum < 1 || rowNum > doc.lines) return null;
  const line = doc.line(rowNum);
  const text =
    line.length > MINIMAP_MAX_COLS * 2
      ? doc.sliceString(line.from, line.from + MINIMAP_MAX_COLS * 2)
      : line.text;
  return { lineNum: rowNum, text };
}

const metrics = computed(() =>
  computeMinimapMetrics({
    lineCount: totalVisualRows.value,
    canvasHeight: canvasHeight.value,
    viewportHeight: props.viewportHeight,
    scrollTop: props.scrollTop,
    scrollHeight: props.scrollHeight,
    firstVisibleLine: smallWrappedRows.value ? undefined : props.firstVisibleLine,
    lastVisibleLine: smallWrappedRows.value ? undefined : props.lastVisibleLine,
  }),
);

const hoveredVisualRow = computed(() => {
  if (!hovering.value || dragging.value || hoverY.value === null) return null;
  const m = metrics.value;
  if (hoverY.value < m.paddingTop || hoverY.value > m.paddingTop + m.visibleMapHeight + 6) {
    return null;
  }
  return yToMinimapLine(hoverY.value, m, totalVisualRows.value);
});

const hoveredLine = computed(() => {
  if (hoveredVisualRow.value === null) return null;
  return getVisualRow(hoveredVisualRow.value)?.lineNum ?? null;
});

interface HighlightedPreviewLine {
  number: number;
  isTarget: boolean;
  segments: HighlightSegment[];
}

function buildLineSegments(
  doc: Text,
  lineNum: number,
  state: EditorState | null,
  style: HighlightStyle | null,
): HighlightSegment[] {
  const line = doc.line(lineNum);
  const maxChars = 160;
  const truncated = line.length > maxChars;
  const sliceEnd = truncated ? line.from + maxChars : line.to;
  const text = truncated ? doc.sliceString(line.from, sliceEnd) : line.text;
  if (!text) return [{ text: " ", cls: "" }];

  if (state && style) {
    const tree = syntaxTree(state);
    if (tree.length >= sliceEnd && tree.length > 0) {
      const segs: HighlightSegment[] = [];
      let cursor = line.from;
      let hasStyled = false;
      highlightTree(
        tree,
        style,
        (from, to, classes) => {
          const start = Math.max(line.from, from);
          const end = Math.min(sliceEnd, to);
          if (start >= end) return;
          if (start > cursor) {
            segs.push({ text: doc.sliceString(cursor, start), cls: "" });
          }
          if (classes) hasStyled = true;
          segs.push({ text: doc.sliceString(start, end), cls: classes });
          cursor = end;
        },
        line.from,
        sliceEnd,
      );
      if (cursor < sliceEnd) {
        segs.push({ text: doc.sliceString(cursor, sliceEnd), cls: "" });
      }
      if (hasStyled && segs.length) {
        if (truncated) segs.push({ text: "…", cls: "cm-tok-comment" });
        return segs;
      }
    }
  }

  const fallback = highlightPreviewLine(text, props.languageId);
  if (truncated) fallback.push({ text: "…", cls: "cm-tok-comment" });
  return fallback;
}

const previewLines = computed<HighlightedPreviewLine[]>(() => {
  const doc = props.doc;
  const target = hoveredLine.value;
  if (!doc || target === null || doc.lines === 0) return [];
  const radius = 3;
  const windowSize = radius * 2 + 1;
  let start = Math.max(1, target - radius);
  const end = Math.min(doc.lines, start + windowSize - 1);
  start = Math.max(1, end - windowSize + 1);
  const out: HighlightedPreviewLine[] = [];
  for (let num = start; num <= end; num += 1) {
    out.push({
      number: num,
      isTarget: num === target,
      segments: buildLineSegments(doc, num, props.editorState, props.highlightStyle),
    });
  }
  return out;
});

const hoverBandTop = computed(() => {
  if (hoveredVisualRow.value === null) return 0;
  const m = metrics.value;
  return Math.round(m.paddingTop + (hoveredVisualRow.value - 1) * m.linePitch - m.mapScrollTop);
});

const PREVIEW_HEAD_HEIGHT = 25;
const PREVIEW_BODY_PAD = 4;
const PREVIEW_LINE_HEIGHT = 17.825;

const previewStyle = computed(() => {
  const lines = previewLines.value;
  const targetIdx = Math.max(
    0,
    lines.findIndex((item) => item.isTarget),
  );
  const cardHeight =
    PREVIEW_HEAD_HEIGHT + PREVIEW_BODY_PAD * 2 + lines.length * PREVIEW_LINE_HEIGHT;
  const targetCenterOffset =
    PREVIEW_HEAD_HEIGHT + PREVIEW_BODY_PAD + (targetIdx + 0.5) * PREVIEW_LINE_HEIGHT;
  const anchorY = hoverBandTop.value + MINIMAP_LINE_PITCH / 2;
  const maxTop = Math.max(6, canvasHeight.value - cardHeight - 6);
  const clampedTop = Math.max(6, Math.min(maxTop, anchorY - targetCenterOffset));
  return { top: `${Math.round(clampedTop)}px` };
});

function syncTheme(): void {
  isDark.value = document.documentElement.classList.contains("dark");
}

function tokenPalette(dark: boolean): Record<MinimapTokenKind, string> {
  if (dark) {
    return {
      plain: "rgba(229, 229, 229, 0.34)",
      keyword: "rgba(196, 155, 255, 0.62)",
      string: "rgba(134, 219, 154, 0.58)",
      comment: "rgba(161, 161, 161, 0.24)",
      number: "rgba(245, 194, 107, 0.6)",
      heading: "rgba(248, 165, 118, 0.72)",
      key: "rgba(126, 201, 245, 0.6)",
    };
  }
  return {
    plain: "rgba(23, 23, 23, 0.26)",
    keyword: "rgba(126, 75, 206, 0.52)",
    string: "rgba(42, 138, 78, 0.5)",
    comment: "rgba(115, 115, 115, 0.22)",
    number: "rgba(186, 108, 22, 0.52)",
    heading: "rgba(192, 74, 48, 0.62)",
    key: "rgba(38, 116, 178, 0.52)",
  };
}

function drawMinimap(): void {
  rafId = null;
  const canvas = canvasRef.value;
  const width = canvasWidth.value;
  const height = canvasHeight.value;
  if (!canvas || width <= 0 || height <= 0) return;

  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const pixelWidth = Math.round(width * dpr);
  const pixelHeight = Math.round(height * dpr);
  if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
    canvas.width = pixelWidth;
    canvas.height = pixelHeight;
  }

  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);

  if (!props.doc) return;

  const m = metrics.value;
  const palette = tokenPalette(isDark.value);
  const padLeft = 8;
  const padRight = 8;
  const usableWidth = Math.max(12, width - padLeft - padRight);
  const colWidth = usableWidth / MINIMAP_MAX_COLS;

  for (let rowNum = m.startLine; rowNum <= m.endLine; rowNum += 1) {
    const row = getVisualRow(rowNum);
    if (!row) continue;
    const y = Math.round(m.paddingTop + (rowNum - 1) * m.linePitch - m.mapScrollTop);
    if (y + MINIMAP_LINE_HEIGHT < 0 || y > height) continue;

    if (row.lineNum === props.activeLine) {
      ctx.fillStyle = isDark.value ? "rgba(255, 255, 255, 0.08)" : "rgba(0, 0, 0, 0.06)";
      ctx.fillRect(0, y - 1, width, MINIMAP_LINE_PITCH + 1);
    }

    if (!row.text) continue;
    const tokens = getLineTokens(row.text);
    for (const token of tokens) {
      const x = padLeft + token.col * colWidth;
      const w = Math.max(1.5, token.len * colWidth);
      ctx.fillStyle = palette[token.kind];
      ctx.fillRect(x, y, Math.min(w, width - padRight - x), MINIMAP_LINE_HEIGHT);
    }
  }
}

function scheduleDraw(): void {
  if (rafId !== null) return;
  rafId = requestAnimationFrame(drawMinimap);
}

watch(
  [
    () => props.doc,
    () => props.languageId,
    () => props.activeLine,
    () => props.tabSize,
    () => props.wordWrap,
    () => props.scrollTop,
    () => props.scrollHeight,
    () => props.viewportHeight,
    () => props.firstVisibleLine,
    () => props.lastVisibleLine,
    canvasWidth,
    canvasHeight,
    isDark,
  ],
  scheduleDraw,
);

onMounted(() => {
  syncTheme();
  themeObserver = new MutationObserver(syncTheme);
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["class"],
  });

  if (rootRef.value) {
    const updateSize = () => {
      if (!rootRef.value) return;
      canvasWidth.value = rootRef.value.clientWidth;
      canvasHeight.value = rootRef.value.clientHeight;
    };
    updateSize();
    resizeObserver = new ResizeObserver(updateSize);
    resizeObserver.observe(rootRef.value);
  }
  scheduleDraw();
});

onBeforeUnmount(() => {
  if (rafId !== null) cancelAnimationFrame(rafId);
  resizeObserver?.disconnect();
  themeObserver?.disconnect();
});

function localY(event: PointerEvent | MouseEvent): number {
  const rect = rootRef.value?.getBoundingClientRect();
  if (!rect) return 0;
  return event.clientY - rect.top;
}

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0) return;
  const y = localY(event);
  const m = metrics.value;
  hoverY.value = y;
  pointerDownY = y;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);

  const insideSlider = y >= m.sliderTop && y <= m.sliderTop + m.sliderHeight;
  if (insideSlider && m.sliderHeight > 0) {
    dragMode = "slider";
    dragging.value = true;
    dragAnchorRatio = (y - m.sliderTop) / m.sliderHeight;
  } else {
    dragMode = "pending";
    dragging.value = true;
    dragAnchorRatio = 0.5;
    const targetRow = yToMinimapLine(y, m, totalVisualRows.value);
    const targetLine = getVisualRow(targetRow)?.lineNum ?? 1;
    if (m.maxEditorScroll > 0) {
      emit("scrollToLine", targetLine);
    } else {
      emit("jumpToLine", targetLine);
    }
  }
}

function onPointerMove(event: PointerEvent): void {
  const y = localY(event);
  hoverY.value = y;
  if (!dragging.value) return;
  if (dragMode === "pending") {
    if (Math.abs(y - pointerDownY) < 4) return;
    dragMode = "slider";
  }
  const m = metrics.value;
  if (m.maxEditorScroll > 0) {
    emit("scrollTo", yToEditorScrollTop(y, m, dragAnchorRatio));
  }
}

function onPointerUp(): void {
  dragging.value = false;
  dragMode = "";
}

function onPointerEnter(event: PointerEvent): void {
  hovering.value = true;
  hoverY.value = localY(event);
}

function onPointerLeave(): void {
  hovering.value = false;
  hoverY.value = null;
  dragging.value = false;
  dragMode = "";
}

function onWheel(event: WheelEvent): void {
  emit("wheelScroll", event.deltaY);
}
</script>

<template>
  <div
    ref="rootRef"
    class="sol-minimap"
    :class="{ 'is-hovering': hovering, 'is-dragging': dragging }"
    aria-label="代码缩略图预览"
    @pointerenter="onPointerEnter"
    @pointerleave="onPointerLeave"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @wheel.prevent="onWheel"
  >
    <canvas ref="canvasRef" class="sol-minimap-canvas" />

    <!-- 当前可见视口滑块 -->
    <div
      v-if="metrics.sliderHeight > 0"
      class="sol-minimap-slider"
      :style="{
        top: `${metrics.sliderTop}px`,
        height: `${metrics.sliderHeight}px`,
      }"
    />

    <!-- 鼠标悬浮指示线 -->
    <div
      v-if="hoveredLine !== null"
      class="sol-minimap-hover-band"
      :style="{ top: `${hoverBandTop}px` }"
    />

    <!-- 悬浮代码预览卡 -->
    <div
      v-if="hoveredLine !== null && previewLines.length"
      class="sol-minimap-preview"
      :style="previewStyle"
      aria-hidden="true"
    >
      <div class="sol-minimap-preview-head">
        <span>第 {{ hoveredLine }} 行</span>
        <span class="opacity-65">共 {{ docLineCount }} 行</span>
      </div>
      <div class="sol-minimap-preview-body">
        <div
          v-for="item in previewLines"
          :key="item.number"
          class="sol-minimap-preview-line"
          :class="{ 'is-target': item.isTarget }"
        >
          <span class="sol-minimap-preview-no">{{ item.number }}</span>
          <span class="sol-minimap-preview-code">
            <span v-for="(seg, sIdx) in item.segments" :key="sIdx" :class="seg.cls">{{
              seg.text
            }}</span>
          </span>
        </div>
      </div>
    </div>
  </div>
</template>
