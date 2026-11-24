<script setup lang="ts">
defineProps<{
  label?: string;
  hint?: string;
}>();
</script>

<template>
  <div class="sol-settings-row flex items-center justify-between gap-4">
    <div class="min-w-0 flex-1">
      <slot name="label">
        <p class="text-sm">{{ label }}</p>
      </slot>
      <p v-if="hint" class="mt-0.5 text-xs text-muted-foreground">{{ hint }}</p>
    </div>
    <div class="flex shrink-0 items-center gap-2">
      <slot />
    </div>
  </div>
</template>
