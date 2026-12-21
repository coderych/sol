<script setup lang="ts">
import { computed } from "vue";
import type { SearchResult } from "@sol/core";
import EntityIcon from "@/components/EntityIcon.vue";
import { highlightParts } from "@/lib/highlight";

const props = defineProps<{
  result: SearchResult;
  selected: boolean;
  index: number;
  query?: string;
  showPath: boolean;
}>();

defineEmits<{ execute: []; hover: []; contextmenu: [event: MouseEvent] }>();

const tooltip = computed(() => {
  const detail = props.result.subtitle ?? props.result.target;
  return props.showPath && detail ? `${props.result.title}\n${detail}` : props.result.title;
});

const titleParts = computed(() =>
  highlightParts(
    props.result.title,
    props.result.highlight?.field === "title" ? (props.query ?? "") : "",
    props.result.highlight?.kind,
  ),
);
</script>

<template>
  <button
    :id="`sol-result-${props.index}`"
    type="button"
    role="option"
    :aria-selected="props.selected"
    class="relative flex aspect-square w-full min-h-0 min-w-0 cursor-default flex-col items-center justify-center gap-2 rounded-[var(--card-radius)] border px-1.5 pb-1.5 pt-2 text-center transition-[background-color,border-color,transform,box-shadow] duration-[110ms] active:scale-[0.97]"
    :class="
      props.selected
        ? 'sol-result-selected font-medium text-foreground shadow-[var(--shadow-xs)]'
        : 'border-transparent hover:bg-hover-background'
    "
    :title="tooltip"
    @mousemove="$emit('hover')"
    @click="$emit('execute')"
    @contextmenu.prevent="$emit('contextmenu', $event)"
  >
    <EntityIcon
      :kind="
        props.result.kind === 'app' ? 'app' : props.result.kind === 'command' ? 'command' : 'file'
      "
      :app-id="props.result.appId ?? undefined"
      :command-id="props.result.commandId ?? undefined"
      :src="props.result.iconUrl ?? undefined"
      :path="
        props.result.kind === 'file' || props.result.kind === 'directory'
          ? props.result.target
          : undefined
      "
      :size="32"
      :alt="props.result.title"
      :dev="Boolean(props.result.development)"
    />
    <span class="line-clamp-2 h-8 w-full shrink-0 break-words text-[12px] leading-4">
      <span
        v-for="(part, partIndex) in titleParts"
        :key="partIndex"
        :class="part.match ? 'font-semibold text-foreground' : ''"
        >{{ part.text }}</span
      >
    </span>
  </button>
</template>

<style scoped>
.sol-result-selected,
.sol-result-selected:focus-visible {
  border-color: var(--result-selected-border);
  background-color: var(--result-selected-background);
}
</style>
