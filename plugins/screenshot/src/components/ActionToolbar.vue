<script setup lang="ts">
import { computed } from "vue";
import {
  PhArrowClockwise as Redo,
  PhArrowCounterClockwise as Undo,
  PhArrowUpRight as Arrow,
  PhCheck as Check,
  PhImages as Images,
  PhCircle as EllipseIcon,
  PhDownloadSimple as SaveIcon,
  PhHighlighter as HighlighterIcon,
  PhLineSegment as LineIcon,
  PhListNumbers as StepIcon,
  PhPencilSimple as PenIcon,
  PhPushPin as PinIcon,
  PhScan as OcrIcon,
  PhScroll as ScrollIcon,
  PhSquaresFour as MosaicIcon,
  PhSquare as RectIcon,
  PhTextB as BoldIcon,
  PhTextT as TextIcon,
  PhX as CancelIcon,
} from "@phosphor-icons/vue";
import { isMac } from "../lib/platform";
import type { AnnotationTool, MosaicStyle } from "../lib/annotations";

const props = defineProps<{
  tool: AnnotationTool;
  selectedKind: AnnotationTool | null;
  color: string;
  strokeWidth: number;
  fontSize: number;
  fontWeight: 400 | 700;
  shapeFilled: boolean;
  mosaicStyle: MosaicStyle;
  mosaicBrushSize: number;
  nextStepNumber: number;
  canUndo: boolean;
  canRedo: boolean;
  busy: boolean;
  pending: number;
  continuous: boolean;
  ocrBusy: boolean;
  ocrActive: boolean;
  stylePos: { transform: string; top: string };
  subBarAbove: boolean;
}>();

const emit = defineEmits<{
  (e: "update:tool", value: AnnotationTool): void;
  (e: "update:color", value: string): void;
  (e: "update:strokeWidth", value: number): void;
  (e: "update:fontSize", value: number): void;
  (e: "update:fontWeight", value: 400 | 700): void;
  (e: "update:shapeFilled", value: boolean): void;
  (e: "update:mosaicStyle", value: MosaicStyle): void;
  (e: "update:mosaicBrushSize", value: number): void;
  (e: "reset-step"): void;
  (e: "undo"): void;
  (e: "redo"): void;
  (e: "ocr"): void;
  (e: "scroll"): void;
  (e: "pin"): void;
  (e: "save"): void;
  (e: "cancel"): void;
  (e: "confirm"): void;
  (e: "toggle-continuous"): void;
}>();

const COLORS = [
  "#EF4444",
  "#F97316",
  "#FACC15",
  "#22C55E",
  "#3B82F6",
  "#A855F7",
  "#FFFFFF",
  "#18181B",
];

const undoShortcut = isMac ? "⌘Z" : "Ctrl+Z";
const redoShortcut = isMac ? "⌘⇧Z" : "Ctrl+Y";
const saveShortcut = isMac ? "⌘S" : "Ctrl+S";

const STROKE_SIZES = [2, 4, 7];
const MOSAIC_SIZES = [14, 24, 38];
const FONT_SIZES = [14, 18, 24, 32];

const toolButtons: { id: AnnotationTool; label: string; icon: unknown }[] = [
  { id: "rect", label: "矩形 (Shift 正方形)", icon: RectIcon },
  { id: "ellipse", label: "椭圆 (Shift 正圆)", icon: EllipseIcon },
  { id: "arrow", label: "箭头 (Shift 45°)", icon: Arrow },
  { id: "line", label: "直线 (Shift 45°)", icon: LineIcon },
  { id: "pen", label: "画笔", icon: PenIcon },
  { id: "highlighter", label: "荧光笔高亮", icon: HighlighterIcon },
  { id: "mosaic", label: "马赛克 / 模糊", icon: MosaicIcon },
  { id: "text", label: "文字", icon: TextIcon },
  { id: "step", label: "一键序号标注", icon: StepIcon },
];

const effectiveSubTool = computed<AnnotationTool>(() =>
  props.tool !== "select" ? props.tool : (props.selectedKind ?? "select"),
);

const showSubBar = computed(() => effectiveSubTool.value !== "select");

function toggleTool(id: AnnotationTool) {
  emit("update:tool", props.tool === id ? "select" : id);
}
</script>

<template>
  <div
    class="fixed left-2.5 z-30 w-max select-none"
    :style="stylePos"
    @pointerdown.stop
    @dblclick.stop
  >
    <!-- 主操作栏（Sol 主题令牌） -->
    <div
      class="flex items-center gap-0.5 rounded-xl border border-border bg-popover/95 px-2 py-1.5 text-popover-foreground shadow-2xl backdrop-blur-md"
    >
      <!-- 标注工具组 -->
      <button
        v-for="btn in toolButtons"
        :key="btn.id"
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg transition-colors"
        :class="
          tool === btn.id
            ? 'bg-primary text-primary-foreground shadow-xs'
            : 'text-foreground/80 hover:bg-accent hover:text-accent-foreground'
        "
        :title="btn.label"
        @click="toggleTool(btn.id)"
      >
        <component :is="btn.icon" :size="16" :weight="tool === btn.id ? 'fill' : 'regular'" />
      </button>

      <div class="mx-1 h-4 w-px bg-border" />

      <!-- 撤销 / 重做 -->
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg transition-colors"
        :class="
          canUndo
            ? 'text-foreground/80 hover:bg-accent hover:text-accent-foreground'
            : 'cursor-not-allowed text-muted-foreground/40'
        "
        :disabled="!canUndo"
        :title="`撤销 (${undoShortcut})`"
        @click="emit('undo')"
      >
        <Undo :size="15" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg transition-colors"
        :class="
          canRedo
            ? 'text-foreground/80 hover:bg-accent hover:text-accent-foreground'
            : 'cursor-not-allowed text-muted-foreground/40'
        "
        :disabled="!canRedo"
        :title="`重做 (${redoShortcut})`"
        @click="emit('redo')"
      >
        <Redo :size="15" />
      </button>

      <div class="mx-1 h-4 w-px bg-border" />

      <!-- 智能与扩展操作 -->
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg transition-colors disabled:opacity-50"
        :class="
          ocrActive
            ? 'bg-primary text-primary-foreground shadow-xs'
            : 'text-foreground/80 hover:bg-accent hover:text-accent-foreground'
        "
        :disabled="busy || ocrBusy"
        title="提取/直接划选图片文字 (OCR)"
        @click="emit('ocr')"
      >
        <OcrIcon :size="16" :weight="ocrActive ? 'fill' : 'regular'" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg text-foreground/80 transition-colors hover:bg-accent hover:text-accent-foreground disabled:opacity-50"
        :disabled="busy || ocrBusy || continuous || pending > 0"
        title="长截图 (W)"
        @click="emit('scroll')"
      >
        <ScrollIcon :size="16" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg text-foreground/80 transition-colors hover:bg-accent hover:text-accent-foreground disabled:opacity-50"
        :disabled="busy || continuous || pending > 0"
        title="贴图置顶到屏幕"
        @click="emit('pin')"
      >
        <PinIcon :size="15" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg text-foreground/80 transition-colors hover:bg-accent hover:text-accent-foreground disabled:opacity-50"
        :disabled="busy || continuous || pending > 0"
        :title="`保存图片 (${saveShortcut})`"
        @click="emit('save')"
      >
        <SaveIcon :size="15" />
      </button>

      <div class="mx-1 h-4 w-px bg-border" />

      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg disabled:opacity-50"
        :class="continuous ? 'bg-primary text-primary-foreground' : 'hover:bg-accent'"
        :disabled="busy || ocrBusy"
        :aria-pressed="continuous"
        :title="continuous ? '关闭连续截图' : '开启连续截图'"
        aria-label="连续截图"
        @click="emit('toggle-continuous')"
      >
        <Images :size="17" :weight="continuous ? 'fill' : 'regular'" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-destructive/12 hover:text-destructive"
        title="取消 (Esc)"
        @click="emit('cancel')"
      >
        <CancelIcon :size="16" weight="bold" />
      </button>
      <button
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-xs transition-opacity hover:opacity-90 disabled:opacity-50"
        :disabled="busy"
        :title="
          continuous
            ? '暂存截图 (Enter / 双击)'
            : pending
              ? `复制全部 ${pending + 1} 张 (Enter)`
              : '确认并复制到剪贴板 (Enter / 双击)'
        "
        @click="emit('confirm')"
      >
        <Check :size="16" weight="bold" />
      </button>
    </div>

    <!-- 次级属性栏（绝对定位悬浮于主栏上方或下方，绝不挤压主操作栏位置） -->
    <div
      v-if="showSubBar"
      class="absolute right-0 flex w-max items-center gap-2 rounded-xl border border-border bg-popover/95 px-2.5 py-1.5 text-xs text-popover-foreground shadow-xl backdrop-blur-md"
      :class="subBarAbove ? 'bottom-[calc(100%+6px)]' : 'top-[calc(100%+6px)]'"
    >
      <!-- 线条粗细 -->
      <template
        v-if="
          effectiveSubTool === 'rect' ||
          effectiveSubTool === 'ellipse' ||
          effectiveSubTool === 'arrow' ||
          effectiveSubTool === 'line' ||
          effectiveSubTool === 'pen' ||
          effectiveSubTool === 'highlighter'
        "
      >
        <div class="flex items-center gap-1">
          <button
            v-for="s in STROKE_SIZES"
            :key="s"
            type="button"
            class="flex h-6 w-6 items-center justify-center rounded-md transition-colors"
            :class="strokeWidth === s ? 'bg-accent ring-1 ring-primary' : 'hover:bg-accent'"
            :title="`粗细 ${s}px`"
            @click="emit('update:strokeWidth', s)"
          >
            <span
              class="rounded-full bg-foreground"
              :style="{ width: `${s + 3}px`, height: `${s + 3}px` }"
            />
          </button>
        </div>
      </template>

      <!-- 矩形/椭圆 填充开关 -->
      <template v-if="effectiveSubTool === 'rect' || effectiveSubTool === 'ellipse'">
        <div class="h-4 w-px bg-border" />
        <button
          type="button"
          class="rounded-md px-2 py-0.5 text-xs font-medium transition-colors"
          :class="
            shapeFilled
              ? 'bg-primary text-primary-foreground'
              : 'bg-secondary text-secondary-foreground hover:bg-accent'
          "
          @click="emit('update:shapeFilled', !shapeFilled)"
        >
          {{ shapeFilled ? "半透明填充" : "仅描边" }}
        </button>
      </template>

      <!-- 马赛克样式与画笔大小 -->
      <template v-if="effectiveSubTool === 'mosaic'">
        <div class="flex items-center gap-1">
          <button
            type="button"
            class="rounded-md px-2 py-0.5 text-xs font-medium transition-colors"
            :class="
              mosaicStyle === 'pixelate'
                ? 'bg-primary text-primary-foreground'
                : 'bg-secondary text-secondary-foreground hover:bg-accent'
            "
            @click="emit('update:mosaicStyle', 'pixelate')"
          >
            像素马赛克
          </button>
          <button
            type="button"
            class="rounded-md px-2 py-0.5 text-xs font-medium transition-colors"
            :class="
              mosaicStyle === 'blur'
                ? 'bg-primary text-primary-foreground'
                : 'bg-secondary text-secondary-foreground hover:bg-accent'
            "
            @click="emit('update:mosaicStyle', 'blur')"
          >
            高斯模糊
          </button>
        </div>
        <div class="h-4 w-px bg-border" />
        <div class="flex items-center gap-1">
          <button
            v-for="s in MOSAIC_SIZES"
            :key="s"
            type="button"
            class="flex h-6 w-6 items-center justify-center rounded-md transition-colors"
            :class="mosaicBrushSize === s ? 'bg-accent ring-1 ring-primary' : 'hover:bg-accent'"
            :title="`涂抹大小 ${s}px`"
            @click="emit('update:mosaicBrushSize', s)"
          >
            <span
              class="rounded-full bg-foreground/80"
              :style="{
                width: `${Math.round(s / 3) + 2}px`,
                height: `${Math.round(s / 3) + 2}px`,
              }"
            />
          </button>
        </div>
      </template>

      <!-- 文字大小与字重控制 -->
      <template v-if="effectiveSubTool === 'text'">
        <div class="flex items-center gap-1">
          <button
            v-for="fs in FONT_SIZES"
            :key="fs"
            type="button"
            class="rounded-md px-1.5 py-0.5 text-xs font-medium transition-colors"
            :class="
              fontSize === fs
                ? 'bg-primary text-primary-foreground'
                : 'bg-secondary text-secondary-foreground hover:bg-accent'
            "
            @click="emit('update:fontSize', fs)"
          >
            {{ fs }}
          </button>
        </div>
        <div class="h-4 w-px bg-border" />
        <button
          type="button"
          class="flex h-6 w-6 items-center justify-center rounded-md transition-colors"
          :class="
            fontWeight === 700
              ? 'bg-primary text-primary-foreground'
              : 'bg-secondary text-secondary-foreground hover:bg-accent'
          "
          :title="fontWeight === 700 ? '当前粗体，点击切为常规' : '当前常规，点击加粗'"
          @click="emit('update:fontWeight', fontWeight === 700 ? 400 : 700)"
        >
          <BoldIcon :size="14" :weight="fontWeight === 700 ? 'bold' : 'regular'" />
        </button>
      </template>

      <!-- 序号重置 -->
      <template v-if="effectiveSubTool === 'step'">
        <span class="text-xs text-muted-foreground">下一个: #{{ nextStepNumber }}</span>
        <button
          type="button"
          class="rounded-md bg-secondary px-2 py-0.5 text-xs text-secondary-foreground hover:bg-accent"
          @click="emit('reset-step')"
        >
          从 1 开始
        </button>
      </template>

      <!-- 颜色选择器（除马赛克外均显示） -->
      <template v-if="effectiveSubTool !== 'mosaic'">
        <div class="h-4 w-px bg-border" />
        <div class="flex items-center gap-1">
          <button
            v-for="c in COLORS"
            :key="c"
            type="button"
            class="h-4.5 w-4.5 rounded-full border transition-transform hover:scale-110"
            :class="
              color === c
                ? 'scale-110 border-primary ring-2 ring-ring'
                : 'border-black/25 dark:border-white/25'
            "
            :style="{ backgroundColor: c }"
            :title="c"
            @click="emit('update:color', c)"
          />
        </div>
      </template>
    </div>
  </div>
</template>
