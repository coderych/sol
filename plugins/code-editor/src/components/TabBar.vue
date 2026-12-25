<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import { PhPlus, PhX } from "@phosphor-icons/vue";
import type { FileKind } from "../lib/files.js";
import FileTypeIcon from "./FileTypeIcon.vue";

export interface TabSummary {
  id: string;
  name: string;
  pathLabel: string;
  dirty: boolean;
  preview: boolean;
  kind: FileKind;
  isScratch: boolean;
  effectiveLanguageId: string;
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

function scrollTabs(event: WheelEvent): void {
  const el = strip.value;
  if (!el || el.scrollWidth <= el.clientWidth) return;
  el.scrollLeft += event.deltaY || event.deltaX;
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
        'is-scratch': tab.isScratch,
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
        <FileTypeIcon
          :kind="tab.kind"
          :language-id="tab.effectiveLanguageId"
          :name="tab.name"
          :is-scratch="tab.isScratch"
        />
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
      :title="`新建临时草稿 (${modPrefix}N)`"
      aria-label="新建临时草稿"
      @click="emit('create')"
    >
      <PhPlus class="size-3.5" aria-hidden="true" />
    </button>
  </div>
</template>
