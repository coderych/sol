<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { PhCaretRight, PhFilePlus, PhFolder, PhFolderOpen } from "@phosphor-icons/vue";
import { classifyFileName, formatByteSize } from "../lib/files.js";
import { isTempDirectoryName, isVisibleTreeEntry, type TreeNode } from "../lib/workspace.js";
import FileTypeIcon from "./FileTypeIcon.vue";

const props = withDefaults(
  defineProps<{
    node: TreeNode;
    depth: number;
    activePath: string;
    showHidden: boolean;
    draggingPath?: string;
    dropTarget?: string;
    dropActive?: boolean;
    renamingPath?: string;
    renamingValue?: string;
  }>(),
  {
    draggingPath: "",
    dropTarget: "",
    dropActive: false,
    renamingPath: "",
    renamingValue: "",
  },
);

const emit = defineEmits<{
  toggle: [node: TreeNode];
  open: [node: TreeNode];
  pin: [node: TreeNode];
  createFile: [dirNode: TreeNode];
  contextmenu: [node: TreeNode, event: MouseEvent];
  pointerDownNode: [node: TreeNode, event: PointerEvent];
  "update:renamingValue": [value: string];
  commitRename: [node: TreeNode];
  cancelRename: [];
}>();

const renameInput = ref<HTMLInputElement | null>(null);
const isRenaming = computed(
  () => props.node.kind === "file" && props.renamingPath === props.node.path,
);

watch(
  isRenaming,
  (active) => {
    if (!active) return;
    void nextTick(() => {
      const input = renameInput.value;
      if (!input) return;
      input.focus();
      const dot = input.value.lastIndexOf(".");
      if (dot > 0) input.setSelectionRange(0, dot);
      else input.select();
    });
  },
  { immediate: true },
);

const children = computed(() => {
  if (props.node.kind !== "directory" || !props.node.children) return [];
  return props.node.children.filter((child) => isVisibleTreeEntry(child, props.showHidden));
});

const indent = computed(() => 10 + props.depth * 14);
const expanded = computed(() => props.node.kind === "directory" && props.node.expanded);
const isTempDir = computed(
  () => props.node.kind === "directory" && isTempDirectoryName(props.node.name),
);
const fileKind = computed(() =>
  props.node.kind === "file" ? classifyFileName(props.node.name) : "text",
);
const empty = computed(
  () => props.node.kind === "directory" && props.node.children !== null && !children.value.length,
);

function onKeydown(event: KeyboardEvent): void {
  if (isRenaming.value) return;
  if (event.key !== "Enter" && event.key !== " ") return;
  event.preventDefault();
  if (props.node.kind === "directory") emit("toggle", props.node);
  else emit("open", props.node);
}

function onRenameInput(event: Event): void {
  emit("update:renamingValue", (event.target as HTMLInputElement).value);
}
</script>

<template>
  <div v-if="node.kind === 'directory'">
    <div
      class="sol-tree-row group"
      :class="{
        'is-muted-dir': isTempDir,
        'is-drop-target': dropActive && dropTarget === node.path,
      }"
      :data-node-path="node.path"
      :style="{ paddingLeft: `${indent}px` }"
      role="button"
      tabindex="0"
      :title="node.path"
      @click="emit('toggle', node)"
      @keydown="onKeydown"
      @contextmenu.prevent="emit('contextmenu', node, $event)"
    >
      <PhCaretRight
        class="size-3 shrink-0 text-muted-foreground/75 transition-transform"
        :class="expanded ? 'rotate-90' : ''"
        aria-hidden="true"
      />
      <PhFolderOpen
        v-if="expanded"
        class="size-3.5 shrink-0 text-muted-foreground"
        aria-hidden="true"
      />
      <PhFolder v-else class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span class="min-w-0 flex-1 truncate">{{ node.name }}</span>
      <button
        type="button"
        class="sol-tree-action"
        :title="`在 ${node.name} 中新建文件`"
        @pointerdown.stop
        @click.stop="emit('createFile', node)"
      >
        <PhFilePlus class="size-3" aria-hidden="true" />
      </button>
    </div>

    <div v-if="expanded">
      <div v-if="node.loading" class="sol-tree-hint" :style="{ paddingLeft: `${indent + 20}px` }">
        读取中…
      </div>
      <div
        v-else-if="node.error"
        class="sol-tree-hint text-destructive"
        :style="{ paddingLeft: `${indent + 20}px` }"
      >
        {{ node.error }}
      </div>
      <div v-else-if="empty" class="sol-tree-hint" :style="{ paddingLeft: `${indent + 20}px` }">
        空目录
      </div>
      <FileTreeItem
        v-for="child in children"
        :key="child.path"
        :node="child"
        :depth="depth + 1"
        :active-path="activePath"
        :show-hidden="showHidden"
        :dragging-path="draggingPath"
        :drop-target="dropTarget"
        :drop-active="dropActive"
        :renaming-path="renamingPath"
        :renaming-value="renamingValue"
        @toggle="emit('toggle', $event)"
        @open="emit('open', $event)"
        @pin="emit('pin', $event)"
        @create-file="emit('createFile', $event)"
        @contextmenu="(target, event) => emit('contextmenu', target, event)"
        @pointer-down-node="(target, event) => emit('pointerDownNode', target, event)"
        @update:renaming-value="emit('update:renamingValue', $event)"
        @commit-rename="emit('commitRename', $event)"
        @cancel-rename="emit('cancelRename')"
      />
    </div>
  </div>

  <div
    v-else
    class="sol-tree-row"
    :class="{
      'is-active': activePath === node.path,
      'is-dragging': draggingPath === node.path,
    }"
    :data-node-path="node.path"
    :style="{ paddingLeft: `${indent + 16}px` }"
    role="button"
    tabindex="0"
    :title="node.path"
    @pointerdown="!isRenaming && emit('pointerDownNode', node, $event)"
    @click="!isRenaming && emit('open', node)"
    @dblclick="!isRenaming && emit('pin', node)"
    @keydown="onKeydown"
    @contextmenu.prevent="emit('contextmenu', node, $event)"
  >
    <FileTypeIcon :kind="fileKind" :name="node.name" />
    <input
      v-if="isRenaming"
      ref="renameInput"
      type="text"
      class="sol-inline-input"
      :value="renamingValue"
      spellcheck="false"
      aria-label="重命名文件"
      @input="onRenameInput"
      @keydown.enter.prevent.stop="emit('commitRename', node)"
      @keydown.escape.prevent.stop="emit('cancelRename')"
      @blur="emit('commitRename', node)"
      @click.stop
      @dblclick.stop
      @pointerdown.stop
    />
    <span v-else class="min-w-0 flex-1 truncate">{{ node.name }}</span>
    <span
      v-if="!isRenaming && fileKind !== 'text' && node.size !== undefined"
      class="shrink-0 text-[10px] text-muted-foreground/75 tabular-nums"
    >
      {{ formatByteSize(node.size) }}
    </span>
  </div>
</template>
