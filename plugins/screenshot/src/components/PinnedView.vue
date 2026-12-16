<script setup lang="ts">
import { ref } from "vue";
import {
  PhCopy as CopyIcon,
  PhDownloadSimple as SaveIcon,
  PhMagnifyingGlassMinus as ResetZoomIcon,
  PhX as CloseIcon,
} from "@phosphor-icons/vue";

const props = defineProps<{
  imageUrl: string;
  zoom: number;
  opacity: number;
}>();

const emit = defineEmits<{
  (e: "drag"): void;
  (e: "wheel", event: WheelEvent): void;
  (e: "copy"): void;
  (e: "save"): void;
  (e: "reset-zoom"): void;
  (e: "close"): void;
}>();

const menuOpen = ref(false);
const menuPos = ref({ x: 8, y: 8 });

function onContextMenu(e: MouseEvent) {
  e.preventDefault();
  menuPos.value = {
    x: Math.min(window.innerWidth - 132, Math.max(6, e.clientX)),
    y: Math.min(window.innerHeight - 130, Math.max(6, e.clientY)),
  };
  menuOpen.value = true;
}

function onPointerDown(e: PointerEvent) {
  menuOpen.value = false;
  if (e.button !== 0) return;
  emit("drag");
}
</script>

<template>
  <div
    class="group relative h-full w-full cursor-move overflow-hidden rounded-md bg-transparent shadow-2xl ring-2 ring-primary/80 select-none"
    :style="{ opacity: props.opacity }"
    @pointerdown="onPointerDown"
    @dblclick.stop="emit('copy')"
    @wheel.prevent="emit('wheel', $event)"
    @contextmenu="onContextMenu"
  >
    <img
      :src="imageUrl"
      alt="贴图"
      draggable="false"
      class="pointer-events-none block h-full w-full object-contain"
    />

    <!-- 悬浮控制条 -->
    <div
      class="absolute top-1.5 right-1.5 flex items-center gap-1 rounded-lg border border-border bg-popover/90 px-1.5 py-1 text-[11px] text-popover-foreground opacity-0 shadow-lg backdrop-blur-sm transition-opacity group-hover:opacity-100"
      @pointerdown.stop
    >
      <span class="px-1 font-mono text-[10px] text-muted-foreground"
        >{{ Math.round(zoom * 100) }}%</span
      >
      <button
        type="button"
        class="flex h-5 w-5 items-center justify-center rounded hover:bg-accent"
        title="复制图片 (双击)"
        @click="emit('copy')"
      >
        <CopyIcon :size="12" />
      </button>
      <button
        type="button"
        class="flex h-5 w-5 items-center justify-center rounded hover:bg-accent"
        title="保存图片"
        @click="emit('save')"
      >
        <SaveIcon :size="12" />
      </button>
      <button
        type="button"
        class="flex h-5 w-5 items-center justify-center rounded hover:bg-accent"
        title="还原 100%"
        @click="emit('reset-zoom')"
      >
        <ResetZoomIcon :size="12" />
      </button>
      <button
        type="button"
        class="flex h-5 w-5 items-center justify-center rounded hover:bg-destructive/15 hover:text-destructive"
        title="关闭贴图 (Esc)"
        @click="emit('close')"
      >
        <CloseIcon :size="12" />
      </button>
    </div>

    <!-- 右键菜单 -->
    <div
      v-if="menuOpen"
      class="fixed z-50 w-32 rounded-lg border border-border bg-popover/95 p-1 text-xs text-popover-foreground shadow-xl backdrop-blur-md"
      :style="{ left: `${menuPos.x}px`, top: `${menuPos.y}px` }"
      @pointerdown.stop
    >
      <button
        type="button"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-accent"
        @click="
          menuOpen = false;
          emit('copy');
        "
      >
        <CopyIcon :size="13" />
        <span>复制图片</span>
      </button>
      <button
        type="button"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-accent"
        @click="
          menuOpen = false;
          emit('save');
        "
      >
        <SaveIcon :size="13" />
        <span>另存为...</span>
      </button>
      <button
        type="button"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-accent"
        @click="
          menuOpen = false;
          emit('reset-zoom');
        "
      >
        <ResetZoomIcon :size="13" />
        <span>还原 100%</span>
      </button>
      <div class="my-0.5 h-px bg-border" />
      <button
        type="button"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-destructive hover:bg-destructive/10"
        @click="
          menuOpen = false;
          emit('close');
        "
      >
        <CloseIcon :size="13" />
        <span>关闭贴图</span>
      </button>
    </div>
  </div>
</template>
