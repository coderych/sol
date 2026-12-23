<script setup lang="ts">
import {
  PhCode,
  PhEraser,
  PhLink,
  PhTextB,
  PhTextItalic,
  PhTextStrikethrough,
} from "@phosphor-icons/vue";

export type InlineFormatAction = "bold" | "italic" | "strike" | "code" | "link" | "clear";

export interface FormatActiveState {
  bold: boolean;
  italic: boolean;
  strike: boolean;
  code: boolean;
  link: boolean;
}

defineProps<{
  top: number;
  left: number;
  active: FormatActiveState;
}>();

const emit = defineEmits<{
  action: [kind: InlineFormatAction];
}>();

const isMac =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
const mod = isMac ? "⌘" : "Ctrl+";
</script>

<template>
  <div
    class="sol-format-bar"
    :style="{ top: `${top}px`, left: `${left}px` }"
    role="toolbar"
    aria-label="行内格式"
    @mousedown.prevent
  >
    <button
      type="button"
      class="sol-format-btn"
      :class="{ 'is-active': active.bold }"
      :title="`加粗 (${mod}B)`"
      aria-label="加粗"
      @click="emit('action', 'bold')"
    >
      <PhTextB class="size-3.5" weight="bold" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-format-btn"
      :class="{ 'is-active': active.italic }"
      :title="`斜体 (${mod}I)`"
      aria-label="斜体"
      @click="emit('action', 'italic')"
    >
      <PhTextItalic class="size-3.5" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-format-btn"
      :class="{ 'is-active': active.strike }"
      :title="`删除线 (${mod}⇧X)`"
      aria-label="删除线"
      @click="emit('action', 'strike')"
    >
      <PhTextStrikethrough class="size-3.5" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-format-btn"
      :class="{ 'is-active': active.code }"
      :title="`行内代码 (${mod}\`)`"
      aria-label="行内代码"
      @click="emit('action', 'code')"
    >
      <PhCode class="size-3.5" aria-hidden="true" />
    </button>
    <span class="sol-format-sep" aria-hidden="true" />
    <button
      type="button"
      class="sol-format-btn"
      :class="{ 'is-active': active.link }"
      :title="`链接 (${mod}K)`"
      aria-label="链接"
      @click="emit('action', 'link')"
    >
      <PhLink class="size-3.5" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-format-btn"
      :title="`清除格式 (${mod}\\)`"
      aria-label="清除格式"
      @click="emit('action', 'clear')"
    >
      <PhEraser class="size-3.5" aria-hidden="true" />
    </button>
  </div>
</template>
