<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { ref } from "vue";
import { useVModel } from "@vueuse/core";
import { cn } from "cn";

const props = defineProps<{
  defaultValue?: string;
  modelValue?: string;
  class?: HTMLAttributes["class"];
}>();

const emits = defineEmits<{
  (e: "update:modelValue", payload: string): void;
}>();

const modelValue = useVModel(props, "modelValue", emits, {
  passive: true,
  defaultValue: props.defaultValue,
});

const el = ref<HTMLTextAreaElement | null>(null);

defineExpose({
  el,
  focus: () => el.value?.focus(),
  select: () => el.value?.select(),
});
</script>

<template>
  <textarea
    ref="el"
    v-model="modelValue"
    data-slot="textarea"
    :class="
      cn(
        'border-input focus-visible:border-focus-border aria-invalid:border-destructive dark:aria-invalid:border-destructive/50 disabled:bg-muted field-sizing-content flex min-h-16 w-full resize-none rounded-lg border bg-card px-2.5 py-1.5 text-sm shadow-[var(--shadow-xs)] transition-[border-color,box-shadow,background-color] duration-[110ms] outline-none placeholder:text-muted-foreground/75 disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50',
        props.class,
      )
    "
  />
</template>
