<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { cn } from "cn";

const props = defineProps<{
  class?: HTMLAttributes["class"];
}>();
</script>

<template>
  <footer
    data-slot="action-bar"
    :class="
      cn(
        'flex h-[var(--footer-height)] shrink-0 items-center justify-between gap-3 border-t border-border-subtle bg-sidebar/75 px-3 text-xs text-muted-foreground select-none',
        props.class,
      )
    "
  >
    <div class="flex min-w-0 flex-1 items-center gap-2">
      <slot name="left" />
    </div>
    <div class="flex shrink-0 items-center gap-2">
      <slot name="right" />
      <slot />
    </div>
  </footer>
</template>
