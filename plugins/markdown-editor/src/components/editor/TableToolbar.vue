<script setup lang="ts">
import { PhAlignCenterHorizontal, PhAlignLeft, PhAlignRight, PhTrash } from "@phosphor-icons/vue";

export type TableToolbarAction =
  | "add-row-before"
  | "add-row-after"
  | "add-col-before"
  | "add-col-after"
  | "align-left"
  | "align-center"
  | "align-right"
  | "del-row"
  | "del-col"
  | "del-table";

defineProps<{
  top: number;
  left: number;
  alignment: "left" | "center" | "right" | null;
}>();

const emit = defineEmits<{
  action: [kind: TableToolbarAction];
}>();
</script>

<template>
  <div
    class="sol-table-bar"
    :style="{ top: `${top}px`, left: `${left}px` }"
    role="toolbar"
    aria-label="表格操作"
    @mousedown.prevent
  >
    <button
      type="button"
      class="sol-table-btn"
      title="在上方插入行"
      @click="emit('action', 'add-row-before')"
    >
      ↑+行
    </button>
    <button
      type="button"
      class="sol-table-btn"
      title="在下方插入行"
      @click="emit('action', 'add-row-after')"
    >
      ↓+行
    </button>
    <button
      type="button"
      class="sol-table-btn"
      title="在左侧插入列"
      @click="emit('action', 'add-col-before')"
    >
      ←+列
    </button>
    <button
      type="button"
      class="sol-table-btn"
      title="在右侧插入列"
      @click="emit('action', 'add-col-after')"
    >
      →+列
    </button>
    <span class="sol-table-sep" aria-hidden="true" />
    <button
      type="button"
      class="sol-table-btn sol-table-icon-btn"
      :class="{ 'is-active': alignment === 'left' }"
      title="左对齐"
      aria-label="左对齐"
      @click="emit('action', 'align-left')"
    >
      <PhAlignLeft class="size-3.5" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-table-btn sol-table-icon-btn"
      :class="{ 'is-active': alignment === 'center' }"
      title="居中对齐"
      aria-label="居中对齐"
      @click="emit('action', 'align-center')"
    >
      <PhAlignCenterHorizontal class="size-3.5" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-table-btn sol-table-icon-btn"
      :class="{ 'is-active': alignment === 'right' }"
      title="右对齐"
      aria-label="右对齐"
      @click="emit('action', 'align-right')"
    >
      <PhAlignRight class="size-3.5" aria-hidden="true" />
    </button>
    <span class="sol-table-sep" aria-hidden="true" />
    <button
      type="button"
      class="sol-table-btn"
      title="删除当前行"
      @click="emit('action', 'del-row')"
    >
      删行
    </button>
    <button
      type="button"
      class="sol-table-btn"
      title="删除当前列"
      @click="emit('action', 'del-col')"
    >
      删列
    </button>
    <button
      type="button"
      class="sol-table-btn sol-table-icon-btn is-danger"
      title="删除表格"
      aria-label="删除表格"
      @click="emit('action', 'del-table')"
    >
      <PhTrash class="size-3.5" aria-hidden="true" />
    </button>
  </div>
</template>
