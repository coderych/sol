<script setup lang="ts">
import { computed } from "vue";
import type { SearchResult } from "@sol/core";
import { Kbd } from "@sol/ui";
import { PhSpinnerGap as LoaderCircle } from "@phosphor-icons/vue";
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";
import { highlightParts } from "@/lib/highlight";

const props = defineProps<{
  results: SearchResult[];
  selectedIndex: number;
  showPath: boolean;
  executingId: string | null;
  query: string;
}>();

defineEmits<{
  execute: [index: number];
  hover: [index: number];
  resultContextmenu: [result: SearchResult, event: MouseEvent];
}>();
const { t } = useI18n();

const highlightedResults = computed(() =>
  props.results.map((result) => ({
    result,
    titleParts: highlightParts(
      result.title,
      result.highlight?.field === "title" ? props.query : "",
      result.highlight?.kind,
    ),
    keywordParts:
      result.highlight?.field === "keyword"
        ? highlightParts(result.highlight.text, props.query, result.highlight.kind)
        : null,
  })),
);

function groupLabel(id: string): string {
  return t(`group.${id}`);
}
</script>

<template>
  <div class="space-y-0.5">
    <div
      v-for="({ result, titleParts, keywordParts }, index) in highlightedResults"
      :key="result.id"
      :id="`sol-result-${index}`"
      role="option"
      :aria-selected="index === props.selectedIndex"
      class="sol-result-row relative flex min-h-12 cursor-default items-center gap-3 rounded-[var(--result-radius)] border px-3 py-1.5 text-sm transition-[background-color,border-color] duration-[100ms]"
      :class="
        index === props.selectedIndex
          ? 'border-[var(--result-selected-border)] bg-[var(--result-selected-background)] text-foreground'
          : 'border-transparent hover:bg-hover-background'
      "
      :title="result.target"
      @mousemove="$emit('hover', index)"
      @click="$emit('execute', index)"
      @contextmenu.prevent="$emit('resultContextmenu', result, $event)"
    >
      <EntityIcon
        :kind="result.kind === 'app' ? 'app' : result.kind === 'command' ? 'command' : 'file'"
        :app-id="result.appId ?? undefined"
        :command-id="result.commandId ?? undefined"
        :src="result.iconUrl ?? undefined"
        :path="result.kind === 'file' || result.kind === 'directory' ? result.target : undefined"
        :size="24"
        :alt="result.title"
        :dev="Boolean(result.development)"
      />
      <span class="min-w-0 flex-1">
        <span class="block truncate text-[14px] font-medium leading-5">
          <span
            v-for="(part, partIndex) in titleParts"
            :key="partIndex"
            :class="part.match ? 'font-semibold text-foreground' : ''"
            >{{ part.text }}</span
          >
        </span>
        <span
          v-if="props.showPath && result.subtitle"
          class="block truncate text-[11.5px] leading-4 text-muted-foreground/85"
        >
          {{ result.subtitle }}
        </span>
        <span
          v-if="keywordParts"
          class="block truncate text-[11.5px] leading-4 text-muted-foreground/85"
        >
          <span
            v-for="(part, partIndex) in keywordParts"
            :key="partIndex"
            :class="part.match ? 'font-semibold text-foreground' : ''"
            >{{ part.text }}</span
          >
        </span>
      </span>
      <span
        class="shrink-0 rounded-md px-1.5 py-0.5 text-[10.5px] font-medium text-muted-foreground"
        :class="index === props.selectedIndex ? 'bg-background/60' : 'bg-muted/65'"
      >
        {{ groupLabel(result.section) }}
      </span>
      <LoaderCircle
        v-if="props.executingId === result.id"
        class="size-4 shrink-0 animate-spin text-muted-foreground"
        aria-hidden="true"
      />
      <Kbd v-else-if="index === props.selectedIndex" size="xs" class="shrink-0">↵</Kbd>
    </div>
  </div>
</template>
