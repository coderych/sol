<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { ref } from "vue";
import { useVModel } from "@vueuse/core";
import { cn } from "cn";

const props = defineProps<{
  defaultValue?: string | number;
  modelValue?: string | number;
  class?: HTMLAttributes["class"];
}>();

const emits = defineEmits<{
  (e: "update:modelValue", payload: string | number): void;
}>();

const modelValue = useVModel(props, "modelValue", emits, {
  passive: true,
  defaultValue: props.defaultValue,
});

const el = ref<HTMLInputElement | null>(null);

defineExpose({
  el,
  focus: () => el.value?.focus(),
  select: () => el.value?.select(),
});
</script>

<template>
  <input
    ref="el"
    v-model="modelValue"
    data-slot="input"
    :class="
      cn(
        'border-input focus-visible:border-focus-border aria-invalid:border-destructive dark:aria-invalid:border-destructive/50 disabled:bg-muted h-8 rounded-lg border bg-card px-2.5 py-1 text-sm shadow-[var(--shadow-xs)] transition-[border-color,box-shadow,background-color] duration-[110ms] file:h-6 file:text-sm file:font-medium w-full min-w-0 outline-none file:inline-flex file:border-0 file:bg-transparent file:text-foreground placeholder:text-muted-foreground/75 disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50',
        props.class,
      )
    "
  />
</template>
