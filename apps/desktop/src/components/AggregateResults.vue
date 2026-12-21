<script setup lang="ts">
import { computed } from "vue";
import type { SearchResult } from "@sol/core";
import { PhCaretDown as ChevronDown, PhCaretRight as ChevronRight } from "@phosphor-icons/vue";
import ResultCard from "@/components/ResultCard.vue";
import { useI18n } from "@/composables/use-i18n";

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

const expandedSet = computed(() => new Set(props.expandedGroups));

const sections = computed(() => {
  const expanded = expandedSet.value;
  let offset = 0;
  return props.groups.map((group) => {
    const isExpanded = expanded.has(group.id);
    const visible = isExpanded ? group.results : group.results.slice(0, props.columns);
    const section = { group, isExpanded, visible, offset };
    offset += group.results.length;
    return section;
  });
});
</script>

<template>
  <div class="min-w-0">
    <section
      v-for="section in sections"
      :key="section.group.id"
      class="mb-3 min-w-0 last:mb-0"
      :aria-label="groupLabel(section.group.id)"
    >
      <div
        class="flex h-7 items-center justify-between"
        @contextmenu.prevent="$emit('groupContextmenu', section.group.id, $event)"
      >
        <p
          class="flex items-center gap-1.5 px-1.5 text-[11px] font-semibold tracking-[0.04em] uppercase text-muted-foreground/80"
        >
          <span>{{ groupLabel(section.group.id) }}</span>
          <span
            v-if="section.group.results.length > props.columns"
            class="font-mono text-[10px] font-normal tabular-nums text-muted-foreground/60"
          >
            {{ section.group.results.length }}
          </span>
        </p>
        <button
          v-if="section.group.results.length > props.columns"
          type="button"
          class="flex items-center gap-0.5 rounded-md px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-hover-background hover:text-foreground focus-visible:bg-muted"
          :aria-expanded="section.isExpanded"
          @click="$emit('toggleGroup', section.group.id)"
        >
          <ChevronDown v-if="section.isExpanded" class="size-3" />
          <ChevronRight v-else class="size-3" />
          {{ section.isExpanded ? t("search.collapseGroup") : t("search.expandGroup") }}
        </button>
      </div>
      <div
        class="grid w-full min-w-0 gap-2"
        :style="{ gridTemplateColumns: `repeat(${props.columns}, minmax(0, 1fr))` }"
        role="group"
        :aria-label="groupLabel(section.group.id)"
      >
        <ResultCard
          v-for="(result, itemIndex) in section.visible"
          :key="result.id"
          :result="result"
          :query="props.query"
          :show-path="props.showPath"
          :index="section.offset + itemIndex"
          :selected="section.offset + itemIndex === props.selectedIndex"
          @hover="$emit('hover', section.offset + itemIndex)"
          @execute="$emit('execute', section.offset + itemIndex)"
          @contextmenu="$emit('resultContextmenu', result, $event)"
        />
      </div>
    </section>
  </div>
</template>
