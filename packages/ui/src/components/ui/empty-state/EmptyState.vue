<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { cn } from "cn";

const props = defineProps<{
  title: string;
  description?: string;
  class?: HTMLAttributes["class"];
}>();
</script>

<template>
  <div
    data-slot="empty-state"
    :class="
      cn('flex flex-col items-center justify-center gap-2.5 px-6 py-10 text-center', props.class)
    "
  >
    <div
      v-if="$slots.icon"
      class="flex size-11 items-center justify-center rounded-xl border border-border-subtle bg-card text-muted-foreground/75 shadow-[var(--shadow-xs)]"
    >
      <slot name="icon" />
    </div>
    <p class="text-sm font-medium text-foreground/85">{{ title }}</p>
    <p v-if="description" class="max-w-[38ch] text-xs leading-5 text-muted-foreground">
      {{ description }}
    </p>
    <div v-if="$slots.default" class="mt-1 flex items-center justify-center gap-2">
      <slot />
    </div>
  </div>
</template>
