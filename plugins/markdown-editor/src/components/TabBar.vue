<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import { PhFileMd, PhFileText, PhNote, PhNotePencil, PhPlus, PhX } from "@phosphor-icons/vue";

export interface TabSummary {
  id: string;
  name: string;
  pathLabel: string;
  dirty: boolean;
  /** 预览标签：单击打开、下一次单击会被替换，编辑或双击后固定。 */
  preview: boolean;
  sourceKind?: "folder" | "file" | "note" | "scratch";
}

const modPrefix =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent)
    ? "⌘"
    : "Ctrl+";

const props = defineProps<{
  tabs: TabSummary[];
  activeId: string;
}>();

const emit = defineEmits<{
  select: [id: string];
  close: [id: string];
  pin: [id: string];
  create: [];
  reorder: [from: number, to: number];
  contextmenu: [id: string, event: MouseEvent];
}>();

const dragIndex = ref<number | null>(null);
const dragOverIndex = ref<number | null>(null);

function startDrag(index: number, event: DragEvent): void {
  dragIndex.value = index;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", String(index));
  }
}

function onDragOver(index: number): void {
  if (dragIndex.value === null || dragIndex.value === index) {
    dragOverIndex.value = null;
    return;
  }
  dragOverIndex.value = index;
}

function endDrag(): void {
  dragIndex.value = null;
  dragOverIndex.value = null;
}

function dropAt(index: number): void {
  const from = dragIndex.value;
  endDrag();
  if (from === null || from === index) return;
  emit("reorder", from, index);
}

const strip = ref<HTMLElement | null>(null);

watch(
  () => props.activeId,
  () => {
    void nextTick(() => {
      strip.value
        ?.querySelector<HTMLElement>("[data-tab-active='true']")
        ?.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
  },
);

function scrollTabs(event: WheelEvent): void {
  const element = strip.value;
  if (!element) return;
  if (element.scrollWidth <= element.clientWidth) return;
  element.scrollLeft += event.deltaY || event.deltaX;
}

function closeWithMiddle(id: string, event: MouseEvent): void {
  if (event.button !== 1) return;
  event.preventDefault();
  emit("close", id);
}

function onStripDblClick(event: MouseEvent): void {
  if (event.target !== strip.value) return;
  emit("create");
}

function isMarkdownName(name: string): boolean {
  return /\.(md|markdown|mdx)$/i.test(name);
}
</script>

<template>
  <div
    ref="strip"
    class="sol-tabs"
    role="tablist"
    @wheel.prevent="scrollTabs"
    @dblclick="onStripDblClick"
  >
    <div
      v-for="(tab, index) in props.tabs"
      :key="tab.id"
      class="sol-tab"
      :class="{
        'is-active': tab.id === props.activeId,
        'is-preview': tab.preview,
        'is-dirty': tab.dirty,
        'is-drag-over': dragOverIndex === index,
      }"
      :data-tab-active="tab.id === props.activeId"
      draggable="true"
      role="tab"
      :aria-selected="tab.id === props.activeId"
      :title="tab.pathLabel"
      @dblclick.stop="emit('pin', tab.id)"
      @auxclick="closeWithMiddle(tab.id, $event)"
      @contextmenu.prevent="emit('contextmenu', tab.id, $event)"
      @dragstart="startDrag(index, $event)"
      @dragover.prevent="onDragOver(index)"
      @dragend="endDrag"
      @drop.prevent="dropAt(index)"
    >
      <button
        type="button"
        class="sol-tab-title"
        :aria-label="`切换到 ${tab.name}`"
        @click="emit('select', tab.id)"
      >
        <PhNotePencil
          v-if="tab.sourceKind === 'scratch'"
          class="size-3.5 shrink-0 text-muted-foreground"
          aria-hidden="true"
        />
        <PhNote
          v-else-if="tab.sourceKind === 'note'"
          class="size-3.5 shrink-0 text-sky-400"
          aria-hidden="true"
        />
        <PhFileMd
          v-else-if="isMarkdownName(tab.name)"
          class="size-3.5 shrink-0 text-sky-400"
          aria-hidden="true"
        />
        <PhFileText v-else class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <span class="sol-tab-name">{{ tab.name }}</span>
      </button>
      <span class="sol-tab-action">
        <span v-if="tab.dirty" class="sol-tab-dot" aria-label="未保存" />
        <button
          type="button"
          class="sol-tab-close"
          :aria-label="`关闭 ${tab.name}`"
          :title="`关闭 ${tab.name} (${modPrefix}W)`"
          @click.stop="emit('close', tab.id)"
        >
          <PhX class="size-3" aria-hidden="true" />
        </button>
      </span>
    </div>

    <button
      type="button"
      class="sol-tab-add"
      title="新建临时笔记"
      aria-label="新建临时笔记"
      @click="emit('create')"
    >
      <PhPlus class="size-3.5" aria-hidden="true" />
    </button>
  </div>
</template>
