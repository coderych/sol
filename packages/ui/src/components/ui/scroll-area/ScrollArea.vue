<script setup lang="ts">
import type { ScrollAreaRootProps } from "reka-ui";
import type { HTMLAttributes } from "vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { ScrollAreaCorner, ScrollAreaRoot, ScrollAreaViewport } from "reka-ui";
import ScrollBar from "./ScrollBar.vue";

const props = withDefaults(
  defineProps<
    ScrollAreaRootProps & {
      class?: HTMLAttributes["class"];
      horizontal?: boolean;
      vertical?: boolean;
    }
  >(),
  { horizontal: false, vertical: true },
);

const delegatedProps = reactiveOmit(props, "class", "horizontal", "vertical");
</script>

<template>
  <ScrollAreaRoot
    data-slot="scroll-area"
    v-bind="delegatedProps"
    :class="cn('relative flex flex-col overflow-hidden', props.class)"
  >
    <ScrollAreaViewport
      data-slot="scroll-area-viewport"
      :class="
        cn(
          'min-h-0 w-full flex-auto rounded-[inherit] transition-[color,box-shadow] outline-none',
          !props.horizontal && 'overflow-x-hidden! [&>div]:block! [&>div]:w-full [&>div]:min-w-0!',
        )
      "
    >
      <slot />
    </ScrollAreaViewport>
    <ScrollBar v-if="props.vertical" />
    <ScrollBar v-if="props.horizontal" orientation="horizontal" />
    <ScrollAreaCorner />
  </ScrollAreaRoot>
</template>
