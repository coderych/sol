<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { cn } from "cn";

const props = withDefaults(
  defineProps<{
    class?: HTMLAttributes["class"];
    size?: "xs" | "sm" | "md";
  }>(),
  { size: "sm" },
);
</script>

<template>
  <kbd
    data-slot="kbd"
    :class="
      cn(
        'sol-kbd',
        size === 'xs' && 'h-4 min-w-4 px-1 text-[10px]',
        size === 'sm' && 'h-[19px] min-w-[19px] px-1.5 text-[10.5px]',
        size === 'md' && 'h-6 min-w-6 px-2 text-xs',
        props.class,
      )
    "
  >
    <slot />
  </kbd>
</template>
