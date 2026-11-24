<script setup lang="ts">
import { getCurrentWindow } from "@tauri-apps/api/window";

type ResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

/** 无边框窗口没有系统缩放边框，用不可见热区把边缘和角落的拖动交给系统缩放循环。 */
function start(direction: ResizeDirection, event: PointerEvent): void {
  if (event.button !== 0 || event.isPrimary === false) return;
  event.preventDefault();
  event.stopPropagation();
  void getCurrentWindow()
    .startResizeDragging(direction)
    .catch(() => undefined);
}
</script>

<template>
  <div class="pointer-events-none absolute inset-0 z-50" aria-hidden="true">
    <div
      data-window-resize="north"
      class="pointer-events-auto absolute inset-x-3 top-0 h-1.5 cursor-n-resize"
      @pointerdown="start('North', $event)"
    />
    <div
      data-window-resize="south"
      class="pointer-events-auto absolute inset-x-3 bottom-0 h-1.5 cursor-s-resize"
      @pointerdown="start('South', $event)"
    />
    <div
      data-window-resize="west"
      class="pointer-events-auto absolute inset-y-3 left-0 w-1.5 cursor-w-resize"
      @pointerdown="start('West', $event)"
    />
    <div
      data-window-resize="east"
      class="pointer-events-auto absolute inset-y-3 right-0 w-1.5 cursor-e-resize"
      @pointerdown="start('East', $event)"
    />
    <div
      data-window-resize="north-west"
      class="pointer-events-auto absolute left-0 top-0 size-3 cursor-nw-resize"
      @pointerdown="start('NorthWest', $event)"
    />
    <div
      data-window-resize="north-east"
      class="pointer-events-auto absolute right-0 top-0 size-3 cursor-ne-resize"
      @pointerdown="start('NorthEast', $event)"
    />
    <div
      data-window-resize="south-west"
      class="pointer-events-auto absolute bottom-0 left-0 size-3 cursor-sw-resize"
      @pointerdown="start('SouthWest', $event)"
    />
    <div
      data-window-resize="south-east"
      class="pointer-events-auto absolute bottom-0 right-0 size-3 cursor-se-resize"
      @pointerdown="start('SouthEast', $event)"
    />
  </div>
</template>
