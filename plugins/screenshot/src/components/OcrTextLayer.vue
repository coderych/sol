<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { OcrBlock } from "@sol/sdk";
import {
  PhArticle as PanelIcon,
  PhCheck as CheckIcon,
  PhCopy as CopyIcon,
  PhX as CloseIcon,
} from "@phosphor-icons/vue";
import type { DipRect } from "../lib/geometry";
import {
  buildOcrLines,
  computeHighlightRects,
  extractSelectedText,
  hitTestCharPos,
  hitTestWord,
  isPosInRange,
  mergeSelectionRanges,
  normalizeRange,
  selectAllRange,
  type OcrCharPos,
  type OcrLine,
  type OcrSelectionRange,
  type OcrWordBox,
} from "../lib/ocr-selection";

const props = withDefaults(
  defineProps<{
    rect: DipRect;
    blocks: OcrBlock[];
    scaleX: number;
    scaleY: number;
    offsetX?: number;
    offsetY?: number;
    loading: boolean;
    error: string;
  }>(),
  {
    offsetX: 0,
    offsetY: 0,
  },
);

const emit = defineEmits<{
  (e: "copy", text: string): void;
  (e: "copy-all"): void;
  (e: "open-panel"): void;
  (e: "close"): void;
}>();

const containerRef = ref<HTMLElement | null>(null);
const copiedHint = ref(false);
let copiedTimer: ReturnType<typeof setTimeout> | null = null;

// Multi-segment selection state
const committedRanges = ref<OcrSelectionRange[]>([]);
const draftRange = ref<OcrSelectionRange | null>(null);
const hoveredWordId = ref<string | null>(null);

let dragging = false;
let dragAdditive = false;
let dragAnchor: OcrCharPos | null = null;
let dragStartX = 0;
let dragStartY = 0;
let draggedEnough = false;

const OCR_FONT_FAMILY = '"Segoe UI", "Microsoft YaHei UI", system-ui, sans-serif';
let measureCtx: CanvasRenderingContext2D | null = null;
function measureTextWidth(text: string, fontSize: number): number {
  if (!measureCtx && typeof document !== "undefined") {
    measureCtx = document.createElement("canvas").getContext("2d");
  }
  if (!measureCtx) return Math.max(1, text.length * fontSize * 0.6);
  measureCtx.font = `400 ${fontSize}px ${OCR_FONT_FAMILY}`;
  return Math.max(1, measureCtx.measureText(text).width);
}

const ocrLines = computed<OcrLine[]>(() =>
  buildOcrLines(
    props.blocks,
    props.scaleX,
    props.scaleY,
    props.offsetX,
    props.offsetY,
    measureTextWidth,
  ),
);

watch(
  () => props.blocks,
  () => {
    committedRanges.value = [];
    draftRange.value = null;
    hoveredWordId.value = null;
  },
);

const activeRanges = computed<OcrSelectionRange[]>(() => {
  const list = draftRange.value
    ? [...committedRanges.value, draftRange.value]
    : committedRanges.value;
  return mergeSelectionRanges(ocrLines.value, list);
});

const highlightRects = computed(() => computeHighlightRects(ocrLines.value, activeRanges.value));

const selectedText = computed(() => extractSelectedText(ocrLines.value, activeRanges.value));

const activeSegmentCount = computed(() => activeRanges.value.length);

const selectedCharCount = computed(() => selectedText.value.replace(/\s+/g, "").length);

const headerStyle = computed(() => {
  const top = props.rect.top >= 42 ? props.rect.top - 38 : props.rect.top + 8;
  const right = Math.max(8, window.innerWidth - (props.rect.left + props.rect.width));
  return { top: `${top}px`, right: `${right}px` };
});

function toLocalPoint(e: PointerEvent | MouseEvent): { x: number; y: number } {
  return {
    x: e.clientX - props.rect.left,
    y: e.clientY - props.rect.top,
  };
}

function clearSelection() {
  committedRanges.value = [];
  draftRange.value = null;
}

function addOrReplaceRange(range: OcrSelectionRange, additive: boolean) {
  if (additive) {
    committedRanges.value = mergeSelectionRanges(ocrLines.value, [...committedRanges.value, range]);
  } else {
    committedRanges.value = [range];
  }
}

function onLayerPointerDown(e: PointerEvent) {
  if (e.button !== 0 || ocrLines.value.length === 0) return;
  e.preventDefault();

  const { x, y } = toLocalPoint(e);
  const additive = e.ctrlKey || e.metaKey;

  // Triple-click selects entire line
  if (e.detail >= 3) {
    const pos = hitTestCharPos(ocrLines.value, x, y);
    if (pos) {
      const line = ocrLines.value[pos.lineIdx];
      if (line && line.chars.length > 0) {
        addOrReplaceRange(
          {
            start: { lineIdx: line.lineIdx, charIdx: 0 },
            end: { lineIdx: line.lineIdx, charIdx: line.chars.length - 1 },
          },
          additive,
        );
      }
    }
    dragging = false;
    draftRange.value = null;
    return;
  }

  // Double-click selects clicked word
  if (e.detail === 2) {
    const word = hitTestWord(ocrLines.value, x, y, 4);
    if (word) {
      addOrReplaceRange(
        {
          start: { lineIdx: word.lineIdx, charIdx: word.startCharIdx },
          end: { lineIdx: word.lineIdx, charIdx: word.endCharIdx },
        },
        additive,
      );
    }
    dragging = false;
    draftRange.value = null;
    return;
  }

  dragStartX = x;
  dragStartY = y;
  draggedEnough = false;
  dragAdditive = additive;
  dragAnchor = hitTestCharPos(ocrLines.value, x, y);
  dragging = Boolean(dragAnchor);
  draftRange.value = null;

  if (dragging) {
    containerRef.value?.setPointerCapture?.(e.pointerId);
  }
}

function onLayerPointerMove(e: PointerEvent) {
  const { x, y } = toLocalPoint(e);

  if (!dragging || !dragAnchor) {
    const word: OcrWordBox | null = hitTestWord(ocrLines.value, x, y, 2);
    hoveredWordId.value = word?.id ?? null;
    return;
  }

  hoveredWordId.value = null;
  if (!draggedEnough && Math.hypot(x - dragStartX, y - dragStartY) < 3) {
    return;
  }

  if (!draggedEnough) {
    draggedEnough = true;
    if (!dragAdditive) {
      committedRanges.value = [];
    }
  }

  const focus = hitTestCharPos(ocrLines.value, x, y);
  if (focus) {
    draftRange.value = normalizeRange(dragAnchor, focus);
  }
}

function onLayerPointerUp(e: PointerEvent) {
  if (e.button !== 0 || !dragging) return;
  dragging = false;
  containerRef.value?.releasePointerCapture?.(e.pointerId);

  const { x, y } = toLocalPoint(e);

  if (draggedEnough && draftRange.value) {
    addOrReplaceRange(draftRange.value, dragAdditive);
    draftRange.value = null;
    dragAnchor = null;
    return;
  }

  draftRange.value = null;
  dragAnchor = null;

  // Simple click (no drag)
  if (dragAdditive) {
    const word = hitTestWord(ocrLines.value, x, y, 4);
    if (!word) return;
    const clickedPos: OcrCharPos = { lineIdx: word.lineIdx, charIdx: word.startCharIdx };
    const existingIdx = committedRanges.value.findIndex((r) => isPosInRange(clickedPos, r));
    if (existingIdx >= 0) {
      // Ctrl+click on an already-selected segment toggles it off
      committedRanges.value = committedRanges.value.filter((_, idx) => idx !== existingIdx);
    } else {
      addOrReplaceRange(
        {
          start: { lineIdx: word.lineIdx, charIdx: word.startCharIdx },
          end: { lineIdx: word.lineIdx, charIdx: word.endCharIdx },
        },
        true,
      );
    }
  } else {
    clearSelection();
  }
}

function onLayerPointerLeave() {
  if (!dragging) {
    hoveredWordId.value = null;
  }
}

function triggerCopiedHint() {
  copiedHint.value = true;
  if (copiedTimer) clearTimeout(copiedTimer);
  copiedTimer = setTimeout(() => {
    copiedHint.value = false;
    copiedTimer = null;
  }, 1400);
}

function copySelected() {
  const text = selectedText.value;
  if (!text) return;
  emit("copy", text);
  triggerCopiedHint();
}

function isEditableFocused(): boolean {
  const el = document.activeElement;
  if (!el) return false;
  const tag = el.tagName;
  return tag === "TEXTAREA" || tag === "INPUT" || (el as HTMLElement).isContentEditable;
}

function onKeyDown(e: KeyboardEvent) {
  if (isEditableFocused()) return;
  if (!(e.ctrlKey || e.metaKey)) return;
  const key = e.key.toLowerCase();

  if (key === "c" && selectedText.value) {
    e.preventDefault();
    e.stopPropagation();
    copySelected();
    return;
  }

  if (key === "a" && ocrLines.value.length > 0) {
    e.preventDefault();
    e.stopPropagation();
    const all = selectAllRange(ocrLines.value);
    if (all) {
      committedRanges.value = [all];
      draftRange.value = null;
    }
  }
}

onMounted(() => {
  window.addEventListener("keydown", onKeyDown, true);
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeyDown, true);
  if (copiedTimer) clearTimeout(copiedTimer);
});
</script>

<template>
  <!-- 选区顶部快捷选字状态条 -->
  <div
    class="fixed z-30 flex items-center gap-1.5 rounded-lg border border-border bg-popover/95 px-2.5 py-1 text-[11px] text-popover-foreground shadow-xl backdrop-blur-md select-none"
    :style="headerStyle"
    @pointerdown.stop
  >
    <span v-if="loading" class="text-muted-foreground">正在识别选区文字...</span>
    <span v-else-if="error" class="max-w-52 truncate text-destructive">{{ error }}</span>
    <span v-else-if="ocrLines.length === 0" class="text-muted-foreground">未识别到文字</span>
    <span v-else-if="activeSegmentCount > 1" class="text-muted-foreground">
      已选 {{ activeSegmentCount }} 段（{{ selectedCharCount }} 字）
    </span>
    <span v-else-if="activeSegmentCount === 1" class="text-muted-foreground">
      已选 {{ selectedCharCount }} 字 · 按住 Ctrl 可继续多选
    </span>
    <span v-else class="text-muted-foreground">
      已识别 {{ ocrLines.length }} 行 · 划选复制 · 按住 Ctrl 多选
    </span>

    <template v-if="!loading && !error && ocrLines.length > 0">
      <button
        v-if="selectedText"
        type="button"
        class="flex h-5 items-center gap-1 rounded bg-blue-600 px-2 text-[11px] font-medium text-white transition-colors hover:bg-blue-500"
        @click="copySelected"
      >
        <component :is="copiedHint ? CheckIcon : CopyIcon" :size="12" />
        <span>
          {{
            copiedHint
              ? "已复制"
              : activeSegmentCount > 1
                ? `复制选中 (${activeSegmentCount}段)`
                : "复制选中"
          }}
        </span>
      </button>
      <button
        v-if="selectedText"
        type="button"
        class="flex h-5 items-center rounded px-1.5 text-[11px] text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground"
        title="清空已选文字"
        @click="clearSelection"
      >
        清空
      </button>
      <button
        type="button"
        class="flex h-5 items-center gap-1 rounded bg-secondary px-1.5 text-[11px] text-secondary-foreground transition-colors hover:bg-accent"
        title="复制全部识别文字"
        @click="emit('copy-all')"
      >
        <CopyIcon :size="12" />
        <span>复制全文</span>
      </button>
      <button
        type="button"
        class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground"
        title="在文本框中查看/编辑全部文字"
        @click="emit('open-panel')"
      >
        <PanelIcon :size="13" />
      </button>
    </template>

    <button
      type="button"
      class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground"
      title="退出文字选择 (Esc)"
      @click="emit('close')"
    >
      <CloseIcon :size="13" />
    </button>
  </div>

  <!-- 覆盖在选区上的像素对齐自定义划选与 Ctrl 多选文字层 -->
  <div
    v-if="!loading && !error && ocrLines.length > 0"
    ref="containerRef"
    class="fixed z-25 overflow-hidden select-none cursor-text"
    :style="{
      left: `${rect.left}px`,
      top: `${rect.top}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    }"
    @pointerdown.stop="onLayerPointerDown"
    @pointermove.stop="onLayerPointerMove"
    @pointerup.stop="onLayerPointerUp"
    @pointercancel.stop="onLayerPointerUp"
    @pointerleave="onLayerPointerLeave"
    @dblclick.stop.prevent
  >
    <!-- 识别到的文字热区（悬停时轻柔高亮，直观反馈可识别范围） -->
    <template v-for="line in ocrLines" :key="line.id">
      <div
        v-for="word in line.words"
        :key="word.id"
        class="pointer-events-none absolute rounded-[2px] transition-colors duration-75"
        :style="{
          left: `${word.left}px`,
          top: `${word.top}px`,
          width: `${word.width}px`,
          height: `${word.height}px`,
          backgroundColor:
            hoveredWordId === word.id ? 'rgba(59, 130, 246, 0.16)' : 'rgba(59, 130, 246, 0.04)',
        }"
      />
    </template>

    <!-- 选中高亮条（按行合并连续选区，干净圆角蓝色胶囊，绝不出现半字截断或错位锯齿） -->
    <div
      v-for="(box, idx) in highlightRects"
      :key="idx"
      class="pointer-events-none absolute rounded-[3px]"
      :style="{
        left: `${box.left}px`,
        top: `${box.top}px`,
        width: `${box.width}px`,
        height: `${box.height}px`,
        backgroundColor: 'rgba(59, 130, 246, 0.30)',
        boxShadow: 'inset 0 0 0 1px rgba(59, 130, 246, 0.65)',
      }"
    />
  </div>
</template>
