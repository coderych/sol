<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { PhArrowsInSimple, PhArrowsOutSimple } from "@phosphor-icons/vue";
import { ScrollArea } from "@sol/ui";
import type { DipRect } from "../lib/geometry";

const props = defineProps<{
  rect: DipRect;
  viewportW: number;
  viewportH: number;
  previewUrl: string;
  frames: number;
  physHeight: number;
  capturing: boolean;
}>();

const emit = defineEmits<{
  (e: "boundsChange", bounds: { x: number; y: number; width: number; height: number }): void;
}>();

const scrollBodyRef = ref<HTMLElement | null>(null);
const panelRef = ref<HTMLElement | null>(null);
const enlarged = ref(false);

const panelLayout = computed(() => {
  const gap = 12;
  const rightSpace = Math.max(0, props.viewportW - (props.rect.left + props.rect.width + gap) - 8);
  const leftSpace = Math.max(0, props.rect.left - gap - 8);
  const placeRight = rightSpace >= 200 || rightSpace >= leftSpace;
  const availableW = Math.max(160, placeRight ? rightSpace : leftSpace);

  const baseWidth = Math.min(300, Math.max(200, Math.round(props.rect.width * 0.45)));
  const largeWidth = Math.min(520, Math.max(320, Math.round(props.rect.width * 0.85)));
  const width = Math.min(availableW, enlarged.value ? largeWidth : baseWidth);

  const left = placeRight
    ? props.rect.left + props.rect.width + gap
    : Math.max(8, props.rect.left - width - gap);

  const maxHeight = Math.max(
    240,
    Math.min(
      props.viewportH - 24,
      enlarged.value
        ? Math.round(props.viewportH * 0.86)
        : Math.max(props.rect.height, Math.round(props.viewportH * 0.68)),
    ),
  );
  const top = Math.max(12, Math.min(props.rect.top, props.viewportH - maxHeight - 12));

  return { left, top, width, maxHeight };
});

const panelStyle = computed(() => ({
  left: `${panelLayout.value.left}px`,
  top: `${panelLayout.value.top}px`,
  width: `${panelLayout.value.width}px`,
  maxHeight: `${panelLayout.value.maxHeight}px`,
}));

function notifyBounds(): void {
  void nextTick(() => {
    const el = panelRef.value;
    if (!el) return;
    const box = el.getBoundingClientRect();
    emit("boundsChange", {
      x: Math.round(box.left),
      y: Math.round(box.top),
      width: Math.round(box.width),
      height: Math.round(box.height),
    });
  });
}

watch(panelLayout, notifyBounds, { immediate: true });

watch(
  () => [props.previewUrl, props.physHeight] as const,
  () => {
    void nextTick(() => {
      const viewport =
        scrollBodyRef.value?.closest<HTMLElement>('[data-slot="scroll-area-viewport"]') ??
        scrollBodyRef.value;
      if (viewport) {
        viewport.scrollTop = viewport.scrollHeight;
      }
      notifyBounds();
    });
  },
);
</script>

<template>
  <div
    ref="panelRef"
    class="pointer-events-auto fixed z-25 flex flex-col overflow-hidden rounded-lg border border-border bg-popover/94 text-popover-foreground shadow-2xl backdrop-blur-md select-none"
    :style="panelStyle"
    @pointerdown.stop
    @dblclick.stop
    @contextmenu.prevent.stop
  >
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-b border-border px-2.5 py-1.5 font-mono text-[11px] text-muted-foreground"
    >
      <span class="truncate">{{ capturing ? "滚动拼接中" : "长图预览" }}</span>
      <div class="flex shrink-0 items-center gap-1.5">
        <span v-if="physHeight > 0">{{ frames }} 屏 · {{ physHeight }}px</span>
        <button
          type="button"
          class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          :title="enlarged ? '缩小预览' : '放大预览'"
          :aria-label="enlarged ? '缩小预览' : '放大预览'"
          @click="enlarged = !enlarged"
        >
          <PhArrowsInSimple v-if="enlarged" :size="13" />
          <PhArrowsOutSimple v-else :size="13" />
        </button>
      </div>
    </div>
    <ScrollArea class="min-h-0 flex-1 bg-background/60">
      <div ref="scrollBodyRef" class="p-1.5">
        <img
          v-if="previewUrl"
          :src="previewUrl"
          alt="长截图预览"
          draggable="false"
          class="block w-full rounded-xs"
        />
        <div v-else class="py-8 text-center text-xs text-muted-foreground">
          {{ capturing ? "正在采集首屏..." : "等待滚动" }}
        </div>
      </div>
    </ScrollArea>
  </div>
</template>
