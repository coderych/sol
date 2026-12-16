<script setup lang="ts">
import { computed } from "vue";
import type { SearchResult } from "@sol/core";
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
  <div>
    <div
      v-for="({ result, titleParts, keywordParts }, index) in highlightedResults"
      :key="result.id"
      :id="`sol-result-${index}`"
      role="option"
      :aria-selected="index === props.selectedIndex"
      class="sol-result-row flex min-h-12 cursor-default items-center gap-3 rounded-[var(--result-radius)] px-3 py-1.5 text-sm"
      :class="
        index === props.selectedIndex
          ? 'bg-[var(--result-selected-background)] text-foreground'
          : 'hover:bg-hover-background'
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
        <span class="block truncate">
          <span
            v-for="(part, partIndex) in titleParts"
            :key="partIndex"
            :class="part.match ? 'font-semibold text-foreground' : ''"
            >{{ part.text }}</span
          >
        </span>
        <span
          v-if="props.showPath && result.subtitle"
          class="block truncate text-xs text-muted-foreground"
        >
          {{ result.subtitle }}
        </span>
        <span v-if="keywordParts" class="block truncate text-xs text-muted-foreground">
          <span
            v-for="(part, partIndex) in keywordParts"
            :key="partIndex"
            :class="part.match ? 'font-semibold text-foreground' : ''"
            >{{ part.text }}</span
          >
        </span>
      </span>
      <span class="shrink-0 text-xs text-muted-foreground">
        {{ groupLabel(result.section) }}
      </span>
      <LoaderCircle
        v-if="props.executingId === result.id"
        class="size-4 animate-spin text-muted-foreground"
        aria-hidden="true"
      />
    </div>
  </div>
</template>
