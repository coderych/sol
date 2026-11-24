<script setup lang="ts">
import type { SearchResult } from "@sol/core";
import { PhCaretDown as ChevronDown, PhCaretRight as ChevronRight } from "@phosphor-icons/vue";
import ResultCard from "@/components/ResultCard.vue";
import { useI18n } from "@/composables/use-i18n";
import { resultIndex } from "@/lib/result-navigation";

const props = defineProps<{
  groups: Array<{ id: string; results: SearchResult[] }>;
  selectedIndex: number;
  expandedGroups: string[];
  columns: number;
  query?: string;
  showPath: boolean;
}>();

defineEmits<{
  execute: [index: number];
  hover: [index: number];
  toggleGroup: [id: string];
  groupContextmenu: [id: string, event: MouseEvent];
  resultContextmenu: [result: SearchResult, event: MouseEvent];
}>();
const { t } = useI18n();

function groupLabel(id: string): string {
  return t(`group.${id}`);
}

function groupVisible(group: { id: string; results: SearchResult[] }): SearchResult[] {
  return props.expandedGroups.includes(group.id)
    ? group.results
    : group.results.slice(0, props.columns);
}

function flatIndex(id: string, groupId: string): number {
  return resultIndex(props.groups, groupId, id);
}
</script>

<template>
  <div class="min-w-0">
    <section
      v-for="group in props.groups"
      :key="group.id"
      class="mb-2 min-w-0 last:mb-0"
      :aria-label="groupLabel(group.id)"
    >
      <div
        class="flex h-7 items-center justify-between"
        @contextmenu.prevent="$emit('groupContextmenu', group.id, $event)"
      >
        <p
          class="flex items-center gap-1 text-[11px] font-medium uppercase tracking-wide text-muted-foreground"
        >
          {{ groupLabel(group.id) }}
        </p>
        <button
          v-if="group.results.length > props.columns"
          type="button"
          class="flex items-center gap-0.5 rounded-md px-1.5 py-0.5 text-[11px] text-muted-foreground hover:bg-hover-background focus-visible:bg-muted"
          :aria-expanded="props.expandedGroups.includes(group.id)"
          @click="$emit('toggleGroup', group.id)"
        >
          <ChevronDown v-if="props.expandedGroups.includes(group.id)" class="size-3" />
          <ChevronRight v-else class="size-3" />
          {{
            props.expandedGroups.includes(group.id)
              ? t("search.collapseGroup")
              : t("search.expandGroup")
          }}
        </button>
      </div>
      <div
        class="grid w-full min-w-0 gap-2"
        :style="{ gridTemplateColumns: `repeat(${props.columns}, minmax(0, 1fr))` }"
        role="group"
        :aria-label="groupLabel(group.id)"
      >
        <ResultCard
          v-for="(result, position) in groupVisible(group)"
          :key="result.id"
          :class="
            props.expandedGroups.includes(group.id) && position >= props.columns
              ? 'sol-card-expand'
              : ''
          "
          :result="result"
          :query="props.query"
          :show-path="props.showPath"
          :index="flatIndex(result.id, group.id)"
          :selected="flatIndex(result.id, group.id) === props.selectedIndex"
          @hover="$emit('hover', flatIndex(result.id, group.id))"
          @execute="$emit('execute', flatIndex(result.id, group.id))"
          @contextmenu="$emit('resultContextmenu', result, $event)"
        />
      </div>
    </section>
  </div>
</template>
