<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import type { WindowResizeDirection } from "@sol/sdk";
import {
  PhArrowsClockwise as ArrowsClockwise,
  PhCopy as Copy,
  PhDownloadSimple as DownloadSimple,
  PhMinus as Minus,
  PhPause as Pause,
  PhPlay as Play,
  PhTrash as Trash,
  PhX as X,
} from "@phosphor-icons/vue";
import { Button } from "@sol/ui";

export interface TrimRange {
  startMs: number;
  endMs: number;
}

const props = defineProps<{
  previewUrl: string;
  previewFormat: "mp4" | "gif";
  previewBytes: number;
  canTrim: boolean;
  busy: boolean;
}>();

const emit = defineEmits<{
  (e: "copy", trim: TrimRange | null): void;
  (e: "export", trim: TrimRange | null): void;
  (e: "minimize"): void;
  (e: "drag"): void;
  (e: "resize", direction: WindowResizeDirection): void;
  (e: "reselect"): void;
  (e: "close"): void;
  (e: "discard"): void;
}>();

const resizeHandles: Array<{ direction: WindowResizeDirection; cls: string }> = [
  { direction: "North", cls: "inset-x-2.5 top-0 h-1.5 cursor-n-resize" },
  { direction: "South", cls: "inset-x-2.5 bottom-0 h-1.5 cursor-s-resize" },
  { direction: "West", cls: "inset-y-2.5 left-0 w-1.5 cursor-w-resize" },
  { direction: "East", cls: "inset-y-2.5 right-0 w-1.5 cursor-e-resize" },
  { direction: "NorthWest", cls: "top-0 left-0 size-2.5 cursor-nw-resize" },
  { direction: "NorthEast", cls: "top-0 right-0 size-2.5 cursor-ne-resize" },
  { direction: "SouthWest", cls: "bottom-0 left-0 size-2.5 cursor-sw-resize" },
  { direction: "SouthEast", cls: "right-0 bottom-0 size-2.5 cursor-se-resize" },
];

const videoEl = ref<HTMLVideoElement | null>(null);
const stripEl = ref<HTMLElement | null>(null);
const videoPlaying = ref(false);
const videoCurrentTime = ref(0);
const videoDuration = ref(0);
const trimStart = ref(0);
const trimEnd = ref(0);
const frameThumbnails = ref<string[]>([]);
let dragKind: "" | "scrub" | "trim-start" | "trim-end" = "";

const trimStartPercent = computed(() => {
  if (videoDuration.value <= 0) return 0;
  return Math.min(100, Math.max(0, (trimStart.value / videoDuration.value) * 100));
});

const trimEndPercent = computed(() => {
  if (videoDuration.value <= 0) return 100;
  return Math.min(
    100,
    Math.max(trimStartPercent.value, (trimEnd.value / videoDuration.value) * 100),
  );
});

const hasTrim = computed(() => {
  if (props.previewFormat !== "mp4" || videoDuration.value <= 0) return false;
  return trimStart.value > 0.05 || trimEnd.value < videoDuration.value - 0.05;
});

const activeTrimRange = computed<TrimRange | null>(() => {
  if (!props.canTrim || !hasTrim.value) return null;
  return {
    startMs: Math.round(trimStart.value * 1000),
    endMs: Math.round(trimEnd.value * 1000),
  };
});

const playheadPercent = computed(() => {
  if (videoDuration.value <= 0) return 0;
  return Math.min(100, Math.max(0, (videoCurrentTime.value / videoDuration.value) * 100));
});

function formatDuration(sec: number): string {
  const totalSec = Math.max(0, Math.floor(sec));
  const m = String(Math.floor(totalSec / 60)).padStart(2, "0");
  const s = String(totalSec % 60).padStart(2, "0");
  return `${m}:${s}`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

let extractToken = 0;
let cancelActiveExtract: (() => void) | null = null;

function disposeProbe(probe: HTMLVideoElement) {
  probe.onloadeddata = null;
  probe.onseeked = null;
  probe.onerror = null;
  probe.removeAttribute("src");
  probe.src = "";
  probe.load();
}

async function extractVideoFrames(srcUrl: string) {
  const token = ++extractToken;
  cancelActiveExtract?.();
  cancelActiveExtract = null;
  frameThumbnails.value = [];
  if (!srcUrl || props.previewFormat !== "mp4") return;

  const probe = document.createElement("video");
  probe.crossOrigin = "anonymous";
  probe.muted = true;
  probe.playsInline = true;
  probe.preload = "auto";
  probe.src = srcUrl;

  let activeTimer: ReturnType<typeof setTimeout> | null = null;
  let resolveWait: (() => void) | null = null;
  const clearWaitTimer = () => {
    if (activeTimer !== null) {
      clearTimeout(activeTimer);
      activeTimer = null;
    }
  };
  cancelActiveExtract = () => {
    clearWaitTimer();
    const wake = resolveWait;
    resolveWait = null;
    wake?.();
  };

  try {
    const ready = await new Promise<boolean>((resolve) => {
      let settled = false;
      const done = (ok: boolean) => {
        if (settled) return;
        settled = true;
        clearWaitTimer();
        resolveWait = null;
        probe.onloadeddata = null;
        probe.onerror = null;
        resolve(ok);
      };
      resolveWait = () => done(false);
      probe.onloadeddata = () => done(true);
      probe.onerror = () => done(false);
      activeTimer = setTimeout(() => done(probe.readyState >= 2), 3000);
    });
    if (!ready || token !== extractToken) return;

    const duration = Number.isFinite(probe.duration) ? probe.duration : 0;
    if (duration <= 0 || probe.videoWidth <= 0 || probe.videoHeight <= 0) return;

    const count = 12;
    const thumbH = 40;
    const thumbW = Math.max(28, Math.round((probe.videoWidth / probe.videoHeight) * thumbH));
    const canvas = document.createElement("canvas");
    canvas.width = thumbW;
    canvas.height = thumbH;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const thumbs: string[] = [];
    for (let i = 0; i < count; i++) {
      if (token !== extractToken) return;
      const t = Math.min(Math.max(0, duration - 0.02), (duration * (i + 0.5)) / count);
      await new Promise<void>((resolve) => {
        let settled = false;
        const done = () => {
          if (settled) return;
          settled = true;
          clearWaitTimer();
          resolveWait = null;
          probe.onseeked = null;
          probe.onerror = null;
          resolve();
        };
        resolveWait = done;
        probe.onseeked = done;
        probe.onerror = done;
        probe.currentTime = Math.max(0, t);
        activeTimer = setTimeout(done, 800);
      });
      if (token !== extractToken) return;
      try {
        ctx.drawImage(probe, 0, 0, thumbW, thumbH);
        thumbs.push(canvas.toDataURL("image/jpeg", 0.72));
      } catch {
        break;
      }
    }
    if (token === extractToken) {
      frameThumbnails.value = thumbs;
    }
  } finally {
    clearWaitTimer();
    if (token === extractToken) {
      cancelActiveExtract = null;
    }
    disposeProbe(probe);
  }
}

watch(
  () => props.previewUrl,
  (url) => {
    void extractVideoFrames(url);
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  extractToken++;
  cancelActiveExtract?.();
  cancelActiveExtract = null;
});

function onHeaderMouseDown(e: MouseEvent) {
  if (e.button !== 0) return;
  if ((e.target as HTMLElement | null)?.closest("button")) return;
  emit("drag");
}

function onLoadedMetadata() {
  const dur = videoEl.value?.duration || 0;
  videoDuration.value = dur;
  videoCurrentTime.value = 0;
  trimStart.value = 0;
  trimEnd.value = dur;
}

function onTimeUpdate() {
  const v = videoEl.value;
  if (!v) return;
  videoCurrentTime.value = v.currentTime || 0;
  if (hasTrim.value && !v.paused && v.currentTime >= trimEnd.value) {
    v.pause();
    v.currentTime = trimEnd.value;
    videoCurrentTime.value = trimEnd.value;
  }
}

function toggleVideoPlay() {
  const v = videoEl.value;
  if (!v) return;
  if (v.paused) {
    if (
      hasTrim.value &&
      (v.currentTime < trimStart.value || v.currentTime >= trimEnd.value - 0.05)
    ) {
      v.currentTime = trimStart.value;
      videoCurrentTime.value = trimStart.value;
    }
    void v.play();
  } else {
    v.pause();
  }
}

function timeAtClientX(clientX: number): number {
  const el = stripEl.value;
  if (!el || videoDuration.value <= 0) return 0;
  const rect = el.getBoundingClientRect();
  const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / Math.max(1, rect.width)));
  return ratio * videoDuration.value;
}

function applyDragAtClientX(clientX: number) {
  const v = videoEl.value;
  if (!v || videoDuration.value <= 0) return;
  const t = timeAtClientX(clientX);
  const minGap = Math.min(0.2, videoDuration.value * 0.05);
  if (dragKind === "scrub") {
    v.currentTime = t;
    videoCurrentTime.value = t;
  } else if (dragKind === "trim-start") {
    const nextStart = Math.max(0, Math.min(trimEnd.value - minGap, t));
    trimStart.value = nextStart;
    if (!v.paused) v.pause();
    v.currentTime = nextStart;
    videoCurrentTime.value = nextStart;
  } else if (dragKind === "trim-end") {
    const nextEnd = Math.min(videoDuration.value, Math.max(trimStart.value + minGap, t));
    trimEnd.value = nextEnd;
    if (!v.paused) v.pause();
    v.currentTime = nextEnd;
    videoCurrentTime.value = nextEnd;
  }
}

function startDrag(kind: "scrub" | "trim-start" | "trim-end", e: PointerEvent) {
  if (props.busy) return;
  dragKind = kind;
  (e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
  applyDragAtClientX(e.clientX);
}

function onDragMove(e: PointerEvent) {
  if (!dragKind) return;
  applyDragAtClientX(e.clientX);
}

function onDragEnd() {
  dragKind = "";
}
</script>

<template>
  <div
    class="relative flex h-full flex-col gap-3 rounded-xl border border-border bg-background p-3.5 shadow-2xl"
  >
    <!-- 8 向边缘拖动缩放手柄 -->
    <div
      v-for="handle in resizeHandles"
      :key="handle.direction"
      aria-hidden="true"
      class="absolute z-40"
      :class="handle.cls"
      @mousedown.left.prevent.stop="emit('resize', handle.direction)"
    />

    <!-- 顶部栏（可拖动窗口，含最小化与关闭） -->
    <div
      class="flex cursor-move items-center justify-between select-none"
      @mousedown="onHeaderMouseDown"
    >
      <div class="flex items-center gap-2 text-xs text-muted-foreground">
        <span class="rounded bg-muted px-1.5 py-0.5 font-medium text-foreground uppercase">
          {{ previewFormat }}
        </span>
        <span>{{ formatBytes(previewBytes) }}</span>
      </div>
      <div class="flex items-center gap-1">
        <button
          type="button"
          title="最小化"
          class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
          @click="emit('minimize')"
        >
          <Minus class="size-4" />
        </button>
        <button
          type="button"
          title="关闭"
          class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
          @click="emit('close')"
        >
          <X class="size-4" />
        </button>
      </div>
    </div>

    <div
      class="flex min-h-0 flex-1 items-center justify-center overflow-hidden rounded-lg bg-black"
    >
      <video
        v-if="previewFormat === 'mp4'"
        ref="videoEl"
        :src="previewUrl"
        autoplay
        playsinline
        class="h-full max-h-full w-full cursor-pointer object-contain"
        @click="toggleVideoPlay"
        @play="videoPlaying = true"
        @pause="videoPlaying = false"
        @ended="videoPlaying = false"
        @loadedmetadata="onLoadedMetadata"
        @timeupdate="onTimeUpdate"
      />
      <img
        v-else
        :src="previewUrl"
        alt="GIF 预览"
        class="h-full max-h-full w-full object-contain"
      />
    </div>

    <!-- 帧时间轴与掐头去尾裁剪条（使用主题色，无动态剪辑按钮） -->
    <div
      v-if="previewFormat === 'mp4'"
      class="flex items-center gap-2.5 rounded-lg border border-border bg-muted/85 px-2.5 py-1.5 shadow-sm"
    >
      <button
        type="button"
        class="flex size-7 shrink-0 items-center justify-center rounded-full border border-border bg-background text-foreground transition hover:bg-accent"
        @click="toggleVideoPlay"
      >
        <Pause v-if="videoPlaying" class="size-3.5" />
        <Play v-else class="size-3.5 translate-x-[0.5px]" />
      </button>

      <div
        ref="stripEl"
        class="relative flex h-9 flex-1 cursor-ew-resize select-none overflow-hidden rounded-md bg-zinc-900/90 shadow-xs"
        @pointerdown="startDrag('scrub', $event)"
        @pointermove="onDragMove"
        @pointerup="onDragEnd"
        @pointercancel="onDragEnd"
      >
        <!-- 缩略图帧条 -->
        <div class="flex h-full w-full gap-px">
          <img
            v-for="(thumb, idx) in frameThumbnails"
            :key="idx"
            :src="thumb"
            alt=""
            draggable="false"
            class="h-full min-w-0 flex-1 object-cover"
          />
        </div>

        <!-- 左侧裁掉暗色遮罩 -->
        <div
          v-if="trimStartPercent > 0"
          class="pointer-events-none absolute inset-y-0 left-0 bg-black/65"
          :style="{ width: `${trimStartPercent}%` }"
        />
        <!-- 右侧裁掉暗色遮罩 -->
        <div
          v-if="trimEndPercent < 100"
          class="pointer-events-none absolute inset-y-0 right-0 bg-black/65"
          :style="{ width: `${100 - trimEndPercent}%` }"
        />

        <!-- 播放指针 -->
        <div
          class="pointer-events-none absolute inset-y-0 z-10 w-0.5 -translate-x-1/2 bg-primary shadow-[0_0_6px_var(--ring)]"
          :style="{ left: `${playheadPercent}%` }"
        />

        <!-- 主题色掐头去尾选区框与左右可拖动手柄 -->
        <div
          v-if="canTrim"
          class="pointer-events-none absolute inset-y-0 z-20 rounded-md border-2 border-primary"
          :style="{
            left: `${trimStartPercent}%`,
            width: `${Math.max(0, trimEndPercent - trimStartPercent)}%`,
          }"
        >
          <div
            role="slider"
            aria-label="裁剪起点"
            :aria-valuenow="Math.round(trimStart * 10) / 10"
            class="pointer-events-auto absolute inset-y-0 left-0 flex w-2.5 cursor-ew-resize items-center justify-center gap-[1.5px] bg-primary"
            @pointerdown.stop="startDrag('trim-start', $event)"
            @pointermove.stop="onDragMove"
            @pointerup.stop="onDragEnd"
            @pointercancel.stop="onDragEnd"
          >
            <span class="h-3 w-[1.5px] rounded-full bg-primary-foreground/85" />
            <span class="h-3 w-[1.5px] rounded-full bg-primary-foreground/85" />
          </div>
          <div
            role="slider"
            aria-label="裁剪终点"
            :aria-valuenow="Math.round(trimEnd * 10) / 10"
            class="pointer-events-auto absolute inset-y-0 right-0 flex w-2.5 cursor-ew-resize items-center justify-center gap-[1.5px] bg-primary"
            @pointerdown.stop="startDrag('trim-end', $event)"
            @pointermove.stop="onDragMove"
            @pointerup.stop="onDragEnd"
            @pointercancel.stop="onDragEnd"
          >
            <span class="h-3 w-[1.5px] rounded-full bg-primary-foreground/85" />
            <span class="h-3 w-[1.5px] rounded-full bg-primary-foreground/85" />
          </div>
        </div>
      </div>

      <span class="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
        {{ formatDuration(hasTrim ? trimEnd - trimStart : videoCurrentTime) }} /
        {{ formatDuration(videoDuration) }}
      </span>
    </div>

    <!-- 底部操作栏 -->
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-1.5">
        <Button size="sm" variant="ghost" :disabled="busy" @click="emit('discard')">
          <Trash class="mr-1 size-3.5" />
          丢弃
        </Button>
        <Button size="sm" variant="ghost" :disabled="busy" @click="emit('reselect')">
          <ArrowsClockwise class="mr-1 size-3.5" />
          重新录制
        </Button>
      </div>

      <div class="flex items-center gap-2">
        <Button size="sm" variant="outline" :disabled="busy" @click="emit('copy', activeTrimRange)">
          <Copy class="mr-1.5 size-3.5" />
          复制到剪贴板
        </Button>
        <Button size="sm" :disabled="busy" @click="emit('export', activeTrimRange)">
          <DownloadSimple class="mr-1.5 size-3.5" />
          导出
        </Button>
      </div>
    </div>
  </div>
</template>
