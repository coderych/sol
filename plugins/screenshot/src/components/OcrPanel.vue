<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { PhCheck as CheckIcon, PhCopy as CopyIcon, PhX as CloseIcon } from "@phosphor-icons/vue";

const props = defineProps<{
  text: string;
  loading: boolean;
  error: string;
}>();

const emit = defineEmits<{
  (e: "copy", value: string): void;
  (e: "close"): void;
}>();

const editableText = ref(props.text);
const copied = ref(false);
let copyTimer: ReturnType<typeof setTimeout> | null = null;

watch(
  () => props.text,
  (val) => {
    editableText.value = val;
  },
);

function handleCopy() {
  if (!editableText.value) return;
  emit("copy", editableText.value);
  copied.value = true;
  if (copyTimer) clearTimeout(copyTimer);
  copyTimer = setTimeout(() => {
    copyTimer = null;
    copied.value = false;
  }, 1500);
}

onBeforeUnmount(() => {
  if (copyTimer) {
    clearTimeout(copyTimer);
    copyTimer = null;
  }
});
</script>

<template>
  <div
    class="fixed top-6 right-6 z-40 flex w-80 max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-xl border border-border bg-popover/95 text-popover-foreground shadow-2xl backdrop-blur-md select-text"
    @pointerdown.stop
    @keydown.stop
  >
    <div class="flex items-center justify-between border-b border-border px-3 py-2">
      <span class="text-xs font-semibold">OCR 文字提取</span>
      <div class="flex items-center gap-1">
        <button
          type="button"
          class="flex h-6 items-center gap-1 rounded-md bg-primary px-2 text-[11px] font-medium text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-50"
          :disabled="loading || !editableText.trim()"
          @click="handleCopy"
        >
          <component :is="copied ? CheckIcon : CopyIcon" :size="13" />
          <span>{{ copied ? "已复制" : "复制全文" }}</span>
        </button>
        <button
          type="button"
          class="flex h-6 w-6 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground"
          title="关闭"
          @click="emit('close')"
        >
          <CloseIcon :size="14" />
        </button>
      </div>
    </div>

    <div class="p-2.5">
      <div v-if="loading" class="py-8 text-center text-xs text-muted-foreground">
        正在识别选区中的文字...
      </div>
      <div v-else-if="error" class="rounded-lg bg-destructive/10 p-2.5 text-xs text-destructive">
        {{ error }}
      </div>
      <textarea
        v-else
        v-model="editableText"
        rows="8"
        placeholder="未识别到文字"
        class="w-full resize-y rounded-lg border border-input bg-background/80 p-2 text-xs leading-relaxed text-foreground outline-none focus:border-primary"
      />
    </div>
  </div>
</template>
