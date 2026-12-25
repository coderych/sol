<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import {
  PhCaretRight,
  PhFileMd,
  PhFilePlus,
  PhFileText,
  PhFolder,
  PhFolderOpen,
  PhNote,
} from "@phosphor-icons/vue";
import { isVisibleEntry, type TreeNode } from "../lib/workspace.js";

const modPrefix =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent)
    ? "⌘"
    : "Ctrl+";

const props = withDefaults(
  defineProps<{
    node: TreeNode;
    depth: number;
    activePath: string;
    selectedPath?: string;
    /** folder：外部目录；library：内置笔记库，分组可悬浮新建笔记。 */
    variant?: "folder" | "library";
    /** 正在拖动的节点路径，用于降低透明度。 */
    draggingPath?: string;
    /** 当前命中的拖放目标分组路径。 */
    dropTarget?: string;
    /** 正在原位重命名的节点路径。 */
    renamingPath?: string;
    /** 原位重命名的当前输入值。 */
    renamingValue?: string;
  }>(),
  {
    selectedPath: "",
    variant: "folder",
    draggingPath: "",
    dropTarget: "",
    renamingPath: "",
    renamingValue: "",
  },
);

const emit = defineEmits<{
  toggle: [node: TreeNode];
  open: [node: TreeNode];
  "open-new": [node: TreeNode];
  pin: [node: TreeNode];
  "create-note": [node: TreeNode];
  contextmenu: [node: TreeNode, event: MouseEvent];
  "pointer-down-node": [node: TreeNode, event: PointerEvent];
  "update:renamingValue": [value: string];
  "commit-rename": [node: TreeNode];
  "cancel-rename": [];
}>();

const renameInput = ref<HTMLInputElement | null>(null);
const isRenaming = computed(() => props.renamingPath === props.node.path);
const draggable = computed(
  () => !isRenaming.value && (props.variant === "library" || props.node.kind === "file"),
);

watch(
  isRenaming,
  (active) => {
    if (!active) return;
    void nextTick(() => {
      const input = renameInput.value;
      if (!input) return;
      input.focus();
      const dot =
        props.variant === "folder" && props.node.kind === "file"
          ? input.value.lastIndexOf(".")
          : -1;
      if (dot > 0) input.setSelectionRange(0, dot);
      else input.select();
    });
  },
  { immediate: true },
);

const children = computed(() => {
  const node = props.node;
  if (node.kind !== "directory" || !node.children) return [];
  if (props.variant === "library") return node.children;
  return node.children.filter((child) => isVisibleEntry(child));
});

const indent = computed(() => 8 + props.depth * 14);
const expanded = computed(() => props.node.kind === "directory" && props.node.expanded);
const empty = computed(
  () => props.node.kind === "directory" && props.node.children !== null && !children.value.length,
);
const isMarkdownFile = computed(
  () => props.node.kind === "file" && /\.(md|markdown|mdx)$/i.test(props.node.name),
);

function activate(): void {
  if (isRenaming.value) return;
  if (props.node.kind === "directory") emit("toggle", props.node);
  else emit("open", props.node);
}

function openFile(event: MouseEvent): void {
  if (isRenaming.value) return;
  if (event.ctrlKey || event.metaKey) emit("open-new", props.node);
  else emit("open", props.node);
}

function onKeydown(event: KeyboardEvent): void {
  if (isRenaming.value) return;
  if (event.key !== "Enter" && event.key !== " ") return;
  event.preventDefault();
  activate();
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
        'is-selected': variant === 'library' && selectedPath === node.path,
        'is-dragging': draggingPath === node.path,
        'is-drop-target': dropTarget === node.path,
      }"
      :data-node-path="node.path"
      @pointerdown="draggable && emit('pointer-down-node', node, $event)"
      :style="{ paddingLeft: `${indent}px` }"
      role="button"
      tabindex="0"
      :title="node.path"
      @click="!isRenaming && emit('toggle', node)"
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
      <input
        v-if="isRenaming"
        ref="renameInput"
        type="text"
        class="sol-inline-input"
        :value="renamingValue"
        spellcheck="false"
        aria-label="重命名"
        @input="onRenameInput"
        @keydown.enter.prevent.stop="emit('commit-rename', node)"
        @keydown.escape.prevent.stop="emit('cancel-rename')"
        @blur="emit('commit-rename', node)"
        @click.stop
        @dblclick.stop
        @pointerdown.stop
      />
      <span v-else class="min-w-0 flex-1 truncate">{{ node.name }}</span>
      <button
        v-if="!isRenaming"
        type="button"
        class="sol-tree-action"
        :aria-label="
          variant === 'library' ? `在 ${node.name} 中新建笔记` : `在 ${node.name} 中新建文件`
        "
        :title="variant === 'library' ? '新建笔记' : `在 ${node.name} 中新建文件`"
        @pointerdown.stop
        @click.stop="emit('create-note', node)"
      >
        <PhFilePlus class="size-3" aria-hidden="true" />
      </button>
      <span v-if="node.loading" class="ml-auto text-[10px] text-muted-foreground">…</span>
    </div>
    <template v-if="expanded">
      <FileTreeItem
        v-for="child in children"
        :key="child.path"
        :node="child"
        :depth="depth + 1"
        :active-path="activePath"
        :selected-path="selectedPath"
        :variant="variant"
        :dragging-path="draggingPath"
        :drop-target="dropTarget"
        :renaming-path="renamingPath"
        :renaming-value="renamingValue"
        @toggle="emit('toggle', $event)"
        @open="emit('open', $event)"
        @open-new="emit('open-new', $event)"
        @pin="emit('pin', $event)"
        @create-note="emit('create-note', $event)"
        @contextmenu="(child, event) => emit('contextmenu', child, event)"
        @pointer-down-node="(node, event) => emit('pointer-down-node', node, event)"
        @update:renaming-value="emit('update:renamingValue', $event)"
        @commit-rename="emit('commit-rename', $event)"
        @cancel-rename="emit('cancel-rename')"
      />
      <p
        v-if="node.error"
        class="sol-tree-hint text-destructive"
        :style="{ paddingLeft: `${indent + 20}px` }"
      >
        {{ node.error }}
      </p>
      <p v-else-if="empty" class="sol-tree-hint" :style="{ paddingLeft: `${indent + 20}px` }">
        {{ variant === "library" ? "空分组" : "没有可显示的文件" }}
      </p>
    </template>
  </div>
  <div
    v-else
    class="sol-tree-row"
    :class="{
      'is-active': activePath === node.path,
      'is-dragging': draggingPath === node.path,
    }"
    :data-node-path="node.path"
    @pointerdown="draggable && emit('pointer-down-node', node, $event)"
    :style="{ paddingLeft: `${indent + 18}px` }"
    role="button"
    tabindex="0"
    :title="`${node.path}　${modPrefix}点击在新窗口打开`"
    @click="openFile($event)"
    @dblclick="!isRenaming && emit('pin', node)"
    @keydown="onKeydown"
    @contextmenu.prevent="emit('contextmenu', node, $event)"
  >
    <PhNote
      v-if="variant === 'library'"
      class="size-3.5 shrink-0 text-sky-400"
      aria-hidden="true"
    />
    <PhFileMd
      v-else-if="isMarkdownFile"
      class="size-3.5 shrink-0 text-sky-400"
      aria-hidden="true"
    />
    <PhFileText v-else class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
    <input
      v-if="isRenaming"
      ref="renameInput"
      type="text"
      class="sol-inline-input"
      :value="renamingValue"
      spellcheck="false"
      aria-label="重命名"
      @input="onRenameInput"
      @keydown.enter.prevent.stop="emit('commit-rename', node)"
      @keydown.escape.prevent.stop="emit('cancel-rename')"
      @blur="emit('commit-rename', node)"
      @click.stop
      @dblclick.stop
      @pointerdown.stop
    />
    <span v-else class="min-w-0 flex-1 truncate">{{ node.name }}</span>
  </div>
</template>
