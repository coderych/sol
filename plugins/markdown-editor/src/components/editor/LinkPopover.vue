<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import {
  PhArrowSquareOut,
  PhCheck,
  PhCopy,
  PhLinkBreak,
  PhPencilSimple,
} from "@phosphor-icons/vue";

const props = defineProps<{
  top: number;
  left: number;
  label: string;
  href: string;
  editing: boolean;
}>();

const emit = defineEmits<{
  open: [href: string];
  copy: [href: string];
  unlink: [];
  "start-edit": [];
  save: [payload: { label: string; href: string }];
  cancel: [];
}>();

const draftLabel = ref(props.label);
const draftHref = ref(props.href);
const hrefInputRef = ref<HTMLInputElement | null>(null);
const copied = ref(false);
let copiedTimer: ReturnType<typeof setTimeout> | undefined;

watch(
  () => [props.label, props.href, props.editing] as const,
  ([label, href, editing]) => {
    draftLabel.value = label;
    draftHref.value = href;
    if (editing) {
      void nextTick(() => {
        hrefInputRef.value?.focus();
        hrefInputRef.value?.select();
      });
    }
  },
  { immediate: true },
);

function submit(): void {
  emit("save", { label: draftLabel.value.trim(), href: draftHref.value.trim() });
}

function handleCopy(): void {
  emit("copy", props.href);
  copied.value = true;
  clearTimeout(copiedTimer);
  copiedTimer = setTimeout(() => {
    copied.value = false;
  }, 1400);
}
</script>

<template>
  <div
    class="sol-link-popover"
    :class="{ 'is-editing': editing }"
    :style="{ top: `${top}px`, left: `${left}px` }"
    role="dialog"
    aria-label="链接操作"
    @mousedown.stop
  >
    <template v-if="!editing">
      <button
        type="button"
        class="sol-link-url"
        :title="href || '未设置地址，点击编辑'"
        @click="href ? emit('open', href) : emit('start-edit')"
      >
        <span class="truncate">{{ href || "未设置链接地址" }}</span>
        <PhArrowSquareOut v-if="href" class="size-3 shrink-0 opacity-70" aria-hidden="true" />
      </button>
      <span class="sol-format-sep" aria-hidden="true" />
      <button
        type="button"
        class="sol-format-btn"
        title="编辑链接"
        aria-label="编辑链接"
        @click="emit('start-edit')"
      >
        <PhPencilSimple class="size-3.5" aria-hidden="true" />
      </button>
      <button
        v-if="href"
        type="button"
        class="sol-format-btn"
        :title="copied ? '已复制' : '复制链接'"
        aria-label="复制链接"
        @click="handleCopy"
      >
        <PhCheck v-if="copied" class="size-3.5" aria-hidden="true" />
        <PhCopy v-else class="size-3.5" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="sol-format-btn is-danger"
        title="取消链接"
        aria-label="取消链接"
        @click="emit('unlink')"
      >
        <PhLinkBreak class="size-3.5" aria-hidden="true" />
      </button>
    </template>

    <form v-else class="sol-link-form" @submit.prevent="submit">
      <label class="sol-link-field">
        <span>文本</span>
        <input
          v-model="draftLabel"
          type="text"
          class="sol-link-input"
          placeholder="显示文本"
          spellcheck="false"
          @keydown.escape.prevent.stop="emit('cancel')"
        />
      </label>
      <label class="sol-link-field">
        <span>地址</span>
        <input
          ref="hrefInputRef"
          v-model="draftHref"
          type="text"
          class="sol-link-input"
          placeholder="https://example.com"
          spellcheck="false"
          @keydown.escape.prevent.stop="emit('cancel')"
        />
      </label>
      <div class="sol-link-actions">
        <button type="button" class="sol-link-btn" @click="emit('cancel')">取消</button>
        <button type="submit" class="sol-link-btn is-primary">应用</button>
      </div>
    </form>
  </div>
</template>
