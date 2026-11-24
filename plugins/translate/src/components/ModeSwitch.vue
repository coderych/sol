<script setup lang="ts">
import { MODE_LABELS, TRANSLATION_MODES, type TranslationMode } from "../lib/translate.js";

defineProps<{ modelValue: TranslationMode; disabled?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [value: TranslationMode] }>();
</script>

<template>
  <div
    class="inline-flex shrink-0 items-center rounded-full border border-border bg-background p-0.5 text-xs"
    role="group"
    aria-label="输出模式"
  >
    <button
      v-for="item in TRANSLATION_MODES"
      :key="item"
      type="button"
      class="rounded-full px-2.5 py-1 font-medium transition-colors disabled:opacity-50"
      :class="
        modelValue === item
          ? 'bg-primary text-primary-foreground shadow-sm'
          : 'text-muted-foreground hover:text-foreground'
      "
      :aria-pressed="modelValue === item"
      :disabled="disabled"
      @click="emit('update:modelValue', item)"
    >
      {{ MODE_LABELS[item] }}
    </button>
  </div>
</template>
