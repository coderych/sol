<script setup lang="ts">
import type { ScrollAreaScrollbarProps } from "reka-ui";
import type { HTMLAttributes } from "vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { ScrollAreaScrollbar, ScrollAreaThumb } from "reka-ui";

const props = withDefaults(
  defineProps<ScrollAreaScrollbarProps & { class?: HTMLAttributes["class"] }>(),
  {
    orientation: "vertical",
  },
);

const delegatedProps = reactiveOmit(props, "class");
</script>

<template>
  <ScrollAreaScrollbar
    data-slot="scroll-area-scrollbar"
    :data-orientation="orientation"
    v-bind="delegatedProps"
    :class="
      cn(
        'data-horizontal:h-(--scrollbar-size) data-horizontal:flex-col data-vertical:h-full data-vertical:w-(--scrollbar-size) flex touch-none p-(--scrollbar-padding) transition-opacity duration-150 select-none',
        props.class,
      )
    "
  >
    <ScrollAreaThumb
      data-slot="scroll-area-thumb"
      class="rounded-full relative flex-1 bg-scrollbar-thumb transition-colors hover:bg-scrollbar-thumb-hover"
    />
  </ScrollAreaScrollbar>
</template>
