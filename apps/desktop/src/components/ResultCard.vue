<script setup lang="ts">
import type { SearchResult } from "@sol/core";
import EntityIcon from "@/components/EntityIcon.vue";

const props = defineProps<{
  result: SearchResult;
  selected: boolean;
  index: number;
}>();

defineEmits<{ execute: []; hover: []; contextmenu: [event: MouseEvent] }>();
</script>

<template>
  <button
    :id="`sol-result-${props.index}`"
    type="button"
    role="option"
    :aria-selected="props.selected"
    class="flex aspect-square w-full min-w-0 cursor-default flex-col items-center justify-center gap-2 rounded-xl border-[1px] px-1.5 py-1 text-center transition-colors duration-100"
    :class="
      props.selected
        ? 'sol-result-selected font-medium text-foreground'
        : 'border-border bg-card hover:bg-hover-background'
    "
    :title="`${props.result.title}\n${props.result.subtitle ?? props.result.target}`"
    @mousemove="$emit('hover')"
    @click="$emit('execute')"
    @contextmenu.prevent="$emit('contextmenu', $event)"
  >
    <EntityIcon
      :kind="
        props.result.pluginId
          ? 'plugin'
          : props.result.kind === 'app'
            ? 'app'
            : props.result.kind === 'command'
              ? 'host'
              : 'file'
      "
      :app-id="props.result.appId ?? undefined"
      :src="props.result.iconUrl ?? undefined"
      :path="
        props.result.kind === 'file' || props.result.kind === 'directory'
          ? props.result.target
          : undefined
      "
      :size="32"
      :alt="props.result.title"
    />
    <span class="w-full shrink-0 truncate text-xs leading-4">
      {{ props.result.title }}
    </span>
  </button>
</template>

<style scoped>
.sol-result-selected,
.sol-result-selected:focus-visible {
  border-color: transparent;
  background-color: var(--result-selected-background);
}
</style>
