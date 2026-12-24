<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { ScrollArea } from "@sol/ui";
import {
  PhArrowClockwise,
  PhArrowSquareOut,
  PhBinary,
  PhCheck,
  PhCheckerboard,
  PhCode,
  PhCopy,
  PhEye,
  PhFilePdf,
  PhFolderOpen,
  PhFrameCorners,
  PhMagnifyingGlassMinus,
  PhMagnifyingGlassPlus,
  PhMoon,
  PhMusicNote,
  PhSun,
  PhVideoCamera,
} from "@phosphor-icons/vue";
import {
  HEX_BYTES_PER_ROW,
  buildHexRows,
  copyHexText,
  detectMagicSignature,
  formatByteSize,
  mimeTypeForFile,
  sha256Hex,
  type FileKind,
} from "../lib/files.js";

const ROWS_PER_PAGE = 256;
const BYTES_PER_PAGE = ROWS_PER_PAGE * HEX_BYTES_PER_ROW;

const props = defineProps<{
  name: string;
  pathLabel: string;
  kind: Exclude<FileKind, "text">;
  bytes: Uint8Array;
  canReveal: boolean;
  canOpenExternal: boolean;
}>();

const emit = defineEmits<{
  reveal: [];
  openExternal: [];
  openSource: [];
  copyText: [text: string, label: string];
}>();

type ViewerMode = "preview" | "hex";
type CanvasBg = "checker" | "light" | "dark";

const hasVisualPreview = computed(() => props.kind !== "binary");
const mode = ref<ViewerMode>(props.kind === "binary" ? "hex" : "preview");
const canvasBg = ref<CanvasBg>("checker");
const zoom = ref<number | "fit">("fit");
const rotation = ref(0);
const panX = ref(0);
const panY = ref(0);
const isPanning = ref(false);
let panOriginX = 0;
let panOriginY = 0;
let panStartX = 0;
let panStartY = 0;

const naturalWidth = ref(0);
const naturalHeight = ref(0);
const imageError = ref(false);
const objectUrl = ref("");
const sha256 = ref<string | null>(null);
const copiedHash = ref(false);
const hexPage = ref(0);
const offsetInput = ref("");

const mimeType = computed(() => mimeTypeForFile(props.name, props.bytes));
const signature = computed(() => detectMagicSignature(props.bytes) ?? mimeType.value);
const sizeLabel = computed(() => formatByteSize(props.bytes.byteLength));
const totalPages = computed(() => Math.max(1, Math.ceil(props.bytes.byteLength / BYTES_PER_PAGE)));
const hexRows = computed(() =>
  buildHexRows(props.bytes, hexPage.value * BYTES_PER_PAGE, ROWS_PER_PAGE),
);

const isImageLike = computed(() => props.kind === "image" || props.kind === "svg");
const zoomPercent = computed(() =>
  zoom.value === "fit" ? "自适应" : `${Math.round(zoom.value * 100)}%`,
);

const pdfSummary = computed(() => {
  if (props.kind !== "pdf") return null;
  const header = new TextDecoder("latin1").decode(props.bytes.subarray(0, 32));
  const versionMatch = /%PDF-(\d+\.\d+)/.exec(header);
  const sample = new TextDecoder("latin1").decode(
    props.bytes.subarray(0, Math.min(props.bytes.length, 2 * 1024 * 1024)),
  );
  const pageMatches = sample.match(/\/Type\s*\/Page\b(?!s)/g);
  return {
    version: versionMatch?.[1] ?? "未知",
    pages: pageMatches?.length ?? null,
  };
});

function revokeCurrentUrl(): void {
  if (objectUrl.value) {
    URL.revokeObjectURL(objectUrl.value);
    objectUrl.value = "";
  }
}

function resetResourceState(): void {
  revokeCurrentUrl();
  mode.value = props.kind === "binary" ? "hex" : "preview";
  zoom.value = "fit";
  rotation.value = 0;
  panX.value = 0;
  panY.value = 0;
  naturalWidth.value = 0;
  naturalHeight.value = 0;
  imageError.value = false;
  hexPage.value = 0;
  offsetInput.value = "";
  sha256.value = null;

  if (props.kind !== "binary") {
    const copy = new Uint8Array(props.bytes.byteLength);
    copy.set(props.bytes);
    const blob = new Blob([copy.buffer], { type: mimeType.value });
    objectUrl.value = URL.createObjectURL(blob);
  }

  const currentBytes = props.bytes;
  void sha256Hex(currentBytes).then((hash) => {
    if (props.bytes === currentBytes) {
      sha256.value = hash;
    }
  });
}

watch(() => [props.bytes, props.kind, props.name], resetResourceState, { immediate: true });
onBeforeUnmount(revokeCurrentUrl);

function onImageLoad(event: Event): void {
  const img = event.target as HTMLImageElement | null;
  if (!img) return;
  naturalWidth.value = img.naturalWidth;
  naturalHeight.value = img.naturalHeight;
}

function stepZoom(factor: number): void {
  const current = zoom.value === "fit" ? 1 : zoom.value;
  const next = Math.max(0.1, Math.min(12, Number((current * factor).toFixed(2))));
  zoom.value = next;
}

function resetView(): void {
  zoom.value = "fit";
  rotation.value = 0;
  panX.value = 0;
  panY.value = 0;
}

function setActualSize(): void {
  zoom.value = 1;
  panX.value = 0;
  panY.value = 0;
}

function rotateClockwise(): void {
  rotation.value = (rotation.value + 90) % 360;
}

function onWheelZoom(event: WheelEvent): void {
  if (!isImageLike.value || mode.value !== "preview") return;
  event.preventDefault();
  stepZoom(event.deltaY < 0 ? 1.15 : 1 / 1.15);
}

function startPan(event: PointerEvent): void {
  if (event.button !== 0 || zoom.value === "fit") return;
  isPanning.value = true;
  panStartX = event.clientX;
  panStartY = event.clientY;
  panOriginX = panX.value;
  panOriginY = panY.value;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture(event.pointerId);
}

function movePan(event: PointerEvent): void {
  if (!isPanning.value) return;
  panX.value = panOriginX + (event.clientX - panStartX);
  panY.value = panOriginY + (event.clientY - panStartY);
}

function endPan(): void {
  isPanning.value = false;
}

function jumpHexOffset(): void {
  const cleaned = offsetInput.value.trim().replace(/^0x/i, "");
  if (!cleaned) return;
  const parsed = Number.parseInt(cleaned, 16);
  if (!Number.isFinite(parsed) || parsed < 0) return;
  const page = Math.min(totalPages.value - 1, Math.floor(parsed / BYTES_PER_PAGE));
  hexPage.value = page;
}

function copySha(): void {
  if (!sha256.value) return;
  emit("copyText", sha256.value, "已复制 SHA-256");
  copiedHash.value = true;
  setTimeout(() => {
    copiedHash.value = false;
  }, 1400);
}

function copyCurrentHex(): void {
  const start = hexPage.value * BYTES_PER_PAGE;
  const slice = props.bytes.subarray(start, Math.min(props.bytes.length, start + 4096));
  emit("copyText", copyHexText(slice, 4096), "已复制当前页十六进制");
}

const imageStyle = computed(() => {
  if (zoom.value === "fit") {
    return {
      transform: `rotate(${rotation.value}deg)`,
      maxWidth: "calc(100% - 32px)",
      maxHeight: "calc(100% - 32px)",
    };
  }
  return {
    transform: `translate(${panX.value}px, ${panY.value}px) scale(${zoom.value}) rotate(${rotation.value}deg)`,
    maxWidth: "none",
    maxHeight: "none",
  };
});
</script>

<template>
  <div class="sol-binary-root">
    <div class="sol-binary-toolbar">
      <div class="sol-binary-group">
        <div class="sol-segmented">
          <button
            v-if="hasVisualPreview"
            type="button"
            class="sol-segment"
            :class="{ 'is-active': mode === 'preview' }"
            @click="mode = 'preview'"
          >
            <PhEye class="size-3.5" aria-hidden="true" />
            <span>预览</span>
          </button>
          <button
            v-if="kind === 'svg'"
            type="button"
            class="sol-segment"
            @click="emit('openSource')"
          >
            <PhCode class="size-3.5" aria-hidden="true" />
            <span>源码</span>
          </button>
          <button
            type="button"
            class="sol-segment"
            :class="{ 'is-active': mode === 'hex' }"
            @click="mode = 'hex'"
          >
            <PhBinary class="size-3.5" aria-hidden="true" />
            <span>Hex</span>
          </button>
        </div>

        <template v-if="isImageLike && mode === 'preview'">
          <span class="sol-toolbar-sep" />
          <button type="button" class="sol-icon-button" title="缩小" @click="stepZoom(1 / 1.25)">
            <PhMagnifyingGlassMinus class="size-3.5" aria-hidden="true" />
          </button>
          <button type="button" class="sol-zoom-pill" title="点击自适应窗口" @click="resetView">
            {{ zoomPercent }}
          </button>
          <button type="button" class="sol-icon-button" title="放大" @click="stepZoom(1.25)">
            <PhMagnifyingGlassPlus class="size-3.5" aria-hidden="true" />
          </button>
          <button type="button" class="sol-zoom-pill" title="原始尺寸 100%" @click="setActualSize">
            1:1
          </button>
          <button type="button" class="sol-icon-button" title="重置视图" @click="resetView">
            <PhFrameCorners class="size-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="sol-icon-button"
            title="顺时针旋转 90°"
            @click="rotateClockwise"
          >
            <PhArrowClockwise class="size-3.5" aria-hidden="true" />
          </button>

          <span class="sol-toolbar-sep" />
          <div class="sol-segmented">
            <button
              type="button"
              class="sol-segment sol-segment-icon"
              :class="{ 'is-active': canvasBg === 'checker' }"
              title="透明棋盘格背景"
              @click="canvasBg = 'checker'"
            >
              <PhCheckerboard class="size-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="sol-segment sol-segment-icon"
              :class="{ 'is-active': canvasBg === 'light' }"
              title="浅色背景"
              @click="canvasBg = 'light'"
            >
              <PhSun class="size-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="sol-segment sol-segment-icon"
              :class="{ 'is-active': canvasBg === 'dark' }"
              title="深色背景"
              @click="canvasBg = 'dark'"
            >
              <PhMoon class="size-3.5" aria-hidden="true" />
            </button>
          </div>
        </template>
      </div>

      <div class="sol-binary-group">
        <span v-if="naturalWidth > 0" class="sol-binary-badge">
          {{ naturalWidth }} × {{ naturalHeight }} px
        </span>
        <span class="sol-binary-badge">{{ sizeLabel }}</span>
        <button
          v-if="mode === 'hex'"
          type="button"
          class="sol-icon-button"
          title="复制当前页 Hex"
          @click="copyCurrentHex"
        >
          <PhCopy class="size-3.5" aria-hidden="true" />
        </button>
        <button
          v-if="canReveal"
          type="button"
          class="sol-icon-button"
          title="在文件管理器中显示"
          @click="emit('reveal')"
        >
          <PhFolderOpen class="size-3.5" aria-hidden="true" />
        </button>
        <button
          v-if="canOpenExternal"
          type="button"
          class="sol-icon-button"
          title="使用系统默认应用打开"
          @click="emit('openExternal')"
        >
          <PhArrowSquareOut class="size-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>

    <!-- Image / SVG Preview -->
    <div
      v-if="isImageLike && mode === 'preview'"
      class="sol-image-stage"
      :class="[
        `is-bg-${canvasBg}`,
        zoom !== 'fit' ? (isPanning ? 'cursor-grabbing' : 'cursor-grab') : '',
      ]"
      @wheel="onWheelZoom"
      @pointerdown="startPan"
      @pointermove="movePan"
      @pointerup="endPan"
      @pointercancel="endPan"
    >
      <img
        v-if="objectUrl && !imageError"
        :src="objectUrl"
        :alt="name"
        class="sol-image-target"
        :style="imageStyle"
        draggable="false"
        @load="onImageLoad"
        @error="imageError = true"
      />
      <div v-else class="sol-binary-fallback">
        <p class="text-sm font-medium text-foreground">无法渲染此图片资源</p>
        <p class="text-xs text-muted-foreground">可切换至 Hex 视图检查文件头或使用系统应用打开。</p>
      </div>
    </div>

    <!-- PDF Info & Launch Card (plugin CSP keeps frame-src 'none') -->
    <ScrollArea
      v-else-if="kind === 'pdf' && mode === 'preview'"
      class="sol-media-scroll"
      type="auto"
    >
      <div class="sol-media-stage">
        <div class="sol-media-card">
          <div class="sol-media-icon">
            <PhFilePdf class="size-7 text-foreground" aria-hidden="true" />
          </div>
          <div class="text-center">
            <p class="text-sm font-medium text-foreground">{{ name }}</p>
            <p class="mt-1 text-xs text-muted-foreground">
              PDF {{ pdfSummary?.version }}
              <template v-if="pdfSummary?.pages"> · 约 {{ pdfSummary.pages }} 页</template>
              · {{ sizeLabel }}
            </p>
          </div>
          <div class="flex flex-wrap items-center justify-center gap-2">
            <button
              v-if="canOpenExternal"
              type="button"
              class="sol-pager-btn"
              @click="emit('openExternal')"
            >
              使用系统默认应用打开
            </button>
            <button type="button" class="sol-pager-btn" @click="mode = 'hex'">切换 Hex 检视</button>
          </div>
        </div>
      </div>
    </ScrollArea>

    <!-- Audio Preview -->
    <ScrollArea
      v-else-if="kind === 'audio' && mode === 'preview'"
      class="sol-media-scroll"
      type="auto"
    >
      <div class="sol-media-stage">
        <div class="sol-media-card">
          <div class="sol-media-icon">
            <PhMusicNote class="size-7 text-foreground" aria-hidden="true" />
          </div>
          <div class="text-center">
            <p class="text-sm font-medium text-foreground">{{ name }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ signature }} · {{ sizeLabel }}</p>
          </div>
          <audio v-if="objectUrl" :src="objectUrl" controls class="w-full max-w-md" />
        </div>
      </div>
    </ScrollArea>

    <!-- Video Preview -->
    <ScrollArea
      v-else-if="kind === 'video' && mode === 'preview'"
      class="sol-media-scroll"
      type="auto"
    >
      <div class="sol-media-stage">
        <div class="sol-video-wrap">
          <video v-if="objectUrl" :src="objectUrl" controls class="sol-video-el" />
          <div v-else class="sol-binary-fallback">
            <PhVideoCamera class="size-10 text-muted-foreground" aria-hidden="true" />
            <p class="text-sm">视频加载失败</p>
          </div>
        </div>
      </div>
    </ScrollArea>

    <!-- Hex + ASCII Inspector -->
    <div v-else class="sol-hex-stage">
      <div class="sol-hex-meta">
        <div class="sol-hex-meta-item">
          <span class="sol-hex-meta-label">识别类型</span>
          <span class="sol-hex-meta-value">{{ signature }}</span>
        </div>
        <div class="sol-hex-meta-item">
          <span class="sol-hex-meta-label">大小</span>
          <span class="sol-hex-meta-value">
            {{ sizeLabel }} ({{ bytes.byteLength.toLocaleString() }} B)
          </span>
        </div>
        <div v-if="sha256" class="sol-hex-meta-item sol-hex-meta-hash">
          <span class="sol-hex-meta-label">SHA-256</span>
          <button type="button" class="sol-hex-hash-btn" :title="sha256" @click="copySha">
            <span class="truncate">{{ sha256 }}</span>
            <PhCheck v-if="copiedHash" class="size-3 shrink-0" aria-hidden="true" />
            <PhCopy v-else class="size-3 shrink-0 opacity-70" aria-hidden="true" />
          </button>
        </div>
      </div>

      <div class="sol-hex-pager">
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="sol-pager-btn"
            :disabled="hexPage <= 0"
            @click="hexPage = Math.max(0, hexPage - 1)"
          >
            上一页
          </button>
          <span class="text-xs text-muted-foreground tabular-nums">
            第 {{ hexPage + 1 }} / {{ totalPages }} 页（0x{{
              (hexPage * BYTES_PER_PAGE).toString(16).padStart(8, "0")
            }}）
          </span>
          <button
            type="button"
            class="sol-pager-btn"
            :disabled="hexPage >= totalPages - 1"
            @click="hexPage = Math.min(totalPages - 1, hexPage + 1)"
          >
            下一页
          </button>
        </div>
        <form class="flex items-center gap-1.5" @submit.prevent="jumpHexOffset">
          <input
            v-model="offsetInput"
            type="text"
            class="sol-offset-input"
            placeholder="跳转偏移 0x..."
            spellcheck="false"
          />
          <button type="submit" class="sol-pager-btn">跳转</button>
        </form>
      </div>

      <ScrollArea class="sol-hex-scroll" type="auto" horizontal>
        <div class="sol-hex-table">
          <div class="sol-hex-header">
            <span class="sol-hex-offset">OFFSET</span>
            <span class="sol-hex-cols">00 01 02 03 04 05 06 07</span>
            <span class="sol-hex-cols">08 09 0a 0b 0c 0d 0e 0f</span>
            <span class="sol-hex-ascii">ASCII</span>
          </div>
          <div v-for="row in hexRows" :key="row.offset" class="sol-hex-row">
            <span class="sol-hex-offset">{{ row.offset }}</span>
            <span class="sol-hex-cols">
              <span
                v-for="(byte, idx) in row.leftHex"
                :key="`l-${idx}`"
                :class="{ 'is-zero': byte === '00' }"
                >{{ byte }}</span
              >
            </span>
            <span class="sol-hex-cols">
              <span
                v-for="(byte, idx) in row.rightHex"
                :key="`r-${idx}`"
                :class="{ 'is-zero': byte === '00' }"
                >{{ byte }}</span
              >
            </span>
            <span class="sol-hex-ascii">{{ row.ascii }}</span>
          </div>
        </div>
      </ScrollArea>
    </div>
  </div>
</template>
