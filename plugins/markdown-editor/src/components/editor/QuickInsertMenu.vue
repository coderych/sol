<script lang="ts">
import type { Component } from "vue";
import {
  PhCheckSquare,
  PhCodeBlock,
  PhListBullets,
  PhListNumbers,
  PhMinus,
  PhQuotes,
  PhTable,
  PhTextHFour,
  PhTextHOne,
  PhTextHThree,
  PhTextHTwo,
  PhTextT,
} from "@phosphor-icons/vue";
import type { BlockKindTarget } from "../../lib/marktext-rules.js";

export interface QuickInsertItem {
  id: BlockKindTarget;
  group: string;
  label: string;
  hint: string;
  keywords: readonly string[];
  icon: Component;
}

export const QUICK_INSERT_ITEMS: readonly QuickInsertItem[] = [
  {
    id: "h1",
    group: "标题",
    label: "一级标题",
    hint: "#",
    keywords: ["h1", "heading", "title", "biaoti", "yiji", "一级标题", "标题"],
    icon: PhTextHOne,
  },
  {
    id: "h2",
    group: "标题",
    label: "二级标题",
    hint: "##",
    keywords: ["h2", "heading", "subtitle", "biaoti", "erji", "二级标题", "标题"],
    icon: PhTextHTwo,
  },
  {
    id: "h3",
    group: "标题",
    label: "三级标题",
    hint: "###",
    keywords: ["h3", "heading", "biaoti", "sanji", "三级标题", "标题"],
    icon: PhTextHThree,
  },
  {
    id: "h4",
    group: "标题",
    label: "四级标题",
    hint: "####",
    keywords: ["h4", "heading", "biaoti", "siji", "四级标题", "标题"],
    icon: PhTextHFour,
  },
  {
    id: "code",
    group: "基础块",
    label: "代码块",
    hint: "```",
    keywords: ["code", "fence", "snippet", "daima", "代码块", "代码"],
    icon: PhCodeBlock,
  },
  {
    id: "table",
    group: "基础块",
    label: "表格",
    hint: "| |",
    keywords: ["table", "grid", "biaoge", "表格"],
    icon: PhTable,
  },
  {
    id: "quote",
    group: "基础块",
    label: "引用",
    hint: ">",
    keywords: ["quote", "blockquote", "yinyong", "引用"],
    icon: PhQuotes,
  },
  {
    id: "hr",
    group: "基础块",
    label: "分割线",
    hint: "---",
    keywords: ["hr", "divider", "line", "fengexian", "分割线", "分隔线"],
    icon: PhMinus,
  },
  {
    id: "paragraph",
    group: "基础块",
    label: "正文段落",
    hint: "¶",
    keywords: ["p", "text", "paragraph", "zhengwen", "正文", "段落"],
    icon: PhTextT,
  },
  {
    id: "ul",
    group: "列表",
    label: "无序列表",
    hint: "-",
    keywords: ["ul", "bullet", "list", "wuxu", "无序列表", "列表"],
    icon: PhListBullets,
  },
  {
    id: "ol",
    group: "列表",
    label: "有序列表",
    hint: "1.",
    keywords: ["ol", "ordered", "number", "list", "youxu", "有序列表", "列表"],
    icon: PhListNumbers,
  },
  {
    id: "task",
    group: "列表",
    label: "任务列表",
    hint: "- [ ]",
    keywords: ["task", "todo", "check", "checkbox", "renwu", "daiban", "任务列表", "待办"],
    icon: PhCheckSquare,
  },
];
</script>

<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";

const props = defineProps<{
  top: number;
  left: number;
  query: string;
  activeIndex: number;
}>();

const emit = defineEmits<{
  select: [kind: BlockKindTarget];
  hover: [index: number];
}>();

const listRef = ref<HTMLElement | null>(null);
let lastPointerX = Number.NaN;
let lastPointerY = Number.NaN;

function onItemMouseMove(index: number, event: MouseEvent): void {
  if (
    Number.isFinite(lastPointerX) &&
    Math.abs(event.clientX - lastPointerX) + Math.abs(event.clientY - lastPointerY) <= 1
  ) {
    return;
  }
  lastPointerX = event.clientX;
  lastPointerY = event.clientY;
  if (index !== props.activeIndex) {
    emit("hover", index);
  }
}

const filtered = computed(() => {
  const needle = props.query.trim().toLowerCase();
  if (!needle) return QUICK_INSERT_ITEMS;
  return QUICK_INSERT_ITEMS.filter(
    (item) =>
      item.label.toLowerCase().includes(needle) ||
      item.id.includes(needle) ||
      item.keywords.some((kw) => kw.includes(needle)),
  );
});

const grouped = computed(() => {
  const groups: Array<{
    name: string;
    items: Array<{ item: QuickInsertItem; flatIndex: number }>;
  }> = [];
  const byName = new Map<
    string,
    { name: string; items: Array<{ item: QuickInsertItem; flatIndex: number }> }
  >();
  filtered.value.forEach((item, flatIndex) => {
    let group = byName.get(item.group);
    if (!group) {
      group = { name: item.group, items: [] };
      byName.set(item.group, group);
      groups.push(group);
    }
    group.items.push({ item, flatIndex });
  });
  return groups;
});

watch(
  () => props.activeIndex,
  () => {
    void nextTick(() => {
      const el = listRef.value?.querySelector<HTMLElement>(".sol-quick-item.is-active");
      el?.scrollIntoView({ block: "nearest" });
    });
  },
);

defineExpose({
  getItems: () => filtered.value,
});
</script>

<template>
  <div
    ref="listRef"
    class="sol-quick-insert"
    :style="{ top: `${top}px`, left: `${left}px` }"
    role="listbox"
    aria-label="快速插入块"
    @mousedown.prevent
  >
    <div v-if="!filtered.length" class="sol-quick-empty">没有匹配的块类型</div>
    <template v-else>
      <div v-for="group in grouped" :key="group.name" class="sol-quick-group">
        <div class="sol-quick-group-title">{{ group.name }}</div>
        <button
          v-for="entry in group.items"
          :key="entry.item.id"
          type="button"
          class="sol-quick-item"
          :class="{ 'is-active': entry.flatIndex === activeIndex }"
          role="option"
          :aria-selected="entry.flatIndex === activeIndex"
          @mousemove="onItemMouseMove(entry.flatIndex, $event)"
          @click="emit('select', entry.item.id)"
        >
          <span class="sol-quick-icon">
            <component :is="entry.item.icon" class="size-3.5" aria-hidden="true" />
          </span>
          <span class="sol-quick-label">{{ entry.item.label }}</span>
          <span class="sol-quick-hint">{{ entry.item.hint }}</span>
        </button>
      </div>
    </template>
  </div>
</template>
