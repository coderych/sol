<script setup lang="ts">
import { computed } from "vue";
import type { BorderOutset } from "./types";

const props = withDefaults(
  defineProps<{
    width: number;
    height: number;
    outset?: BorderOutset;
  }>(),
  {
    outset: () => ({ left: 0, top: 0, right: 0, bottom: 0 }),
  },
);

const STROKE_WIDTH = 2;
const HALF_STROKE = STROKE_WIDTH / 2;

const svgWidth = computed(() => Math.max(0, props.width + props.outset.left + props.outset.right));
const svgHeight = computed(() =>
  Math.max(0, props.height + props.outset.top + props.outset.bottom),
);
const rectWidth = computed(() => Math.max(0, svgWidth.value - STROKE_WIDTH));
const rectHeight = computed(() => Math.max(0, svgHeight.value - STROKE_WIDTH));
</script>

<template>
  <svg
    v-if="svgWidth > 0 && svgHeight > 0"
    class="pointer-events-none absolute overflow-visible"
    aria-hidden="true"
    :style="{
      left: `${-outset.left}px`,
      top: `${-outset.top}px`,
      width: `${svgWidth}px`,
      height: `${svgHeight}px`,
    }"
  >
    <!-- 交替黑白双色虚线：暗底显白虚线、亮底显黑虚线、杂色或拼接背景全程保持高对比度 -->
    <rect
      :x="HALF_STROKE"
      :y="HALF_STROKE"
      :width="rectWidth"
      :height="rectHeight"
      fill="none"
      stroke="rgba(255, 255, 255, 0.96)"
      :stroke-width="STROKE_WIDTH"
      stroke-dasharray="6 6"
      stroke-dashoffset="0"
    />
    <rect
      :x="HALF_STROKE"
      :y="HALF_STROKE"
      :width="rectWidth"
      :height="rectHeight"
      fill="none"
      stroke="rgba(9, 9, 11, 0.92)"
      :stroke-width="STROKE_WIDTH"
      stroke-dasharray="6 6"
      stroke-dashoffset="6"
    />
  </svg>
</template>
