<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import {
  PhCaretRight,
  PhFolder,
  PhFolderOpen,
  PhPencilSimple,
  PhPlus,
  PhTrash,
} from "@phosphor-icons/vue";
import type { ScratchGroupNode, ScratchpadRecord, ScratchTreeNode } from "../lib/scratch.js";
import FileTypeIcon from "./FileTypeIcon.vue";

const props = withDefaults(
  defineProps<{
    node: ScratchTreeNode;
    depth: number;
    activeTabId: string;
    selectedGroupId: string | null;
    renamingKind: "" | "group" | "draft";
    renamingId: string;
    renamingValue: string;
    draggingKey: string;
    dropGroupId: string | null;
    dropActive: boolean;
    badgeFor: (record: ScratchpadRecord) => string | null;
    languageFor: (record: ScratchpadRecord) => string;
  }>(),
  {
    selectedGroupId: null,
    renamingKind: "",
    renamingId: "",
    renamingValue: "",
    draggingKey: "",
    dropGroupId: null,
    dropActive: false,
  },
);

const emit = defineEmits<{
  toggleGroup: [groupId: string];
  selectGroup: [groupId: string];
  createDraftIn: [groupId: string];
  openDraft: [scratchId: string];
  pinDraft: [scratchId: string];
  startRenameGroup: [node: ScratchGroupNode];
  startRenameDraft: [record: ScratchpadRecord];
  deleteDraft: [record: ScratchpadRecord];
  groupContextMenu: [node: ScratchGroupNode, event: MouseEvent];
  draftContextMenu: [record: ScratchpadRecord, event: MouseEvent];
  pointerDownNode: [node: ScratchTreeNode, event: PointerEvent];
  "update:renamingValue": [value: string];
  commitRename: [node: ScratchTreeNode];
  cancelRename: [];
}>();

const renameInput = ref<HTMLInputElement | null>(null);

const isRenaming = computed(
  () => props.renamingKind === props.node.kind && props.renamingId === props.node.id,
);
const nodeDragKey = computed(() => `${props.node.kind}:${props.node.id}`);
const isDragging = computed(() => props.draggingKey === nodeDragKey.value);
const isDropTarget = computed(
  () => props.dropActive && props.node.kind === "group" && props.dropGroupId === props.node.id,
);
const indent = computed(() => 10 + props.depth * 14);
const draftBadge = computed(() =>
  props.node.kind === "draft" ? props.badgeFor(props.node.record) : null,
);
const draftLanguageId = computed(() =>
  props.node.kind === "draft" ? props.languageFor(props.node.record) : "plain",
);

watch(
  isRenaming,
  (active) => {
    if (!active) return;
    void nextTick(() => {
      const input = renameInput.value;
      if (!input) return;
      input.focus();
      input.select();
    });
  },
  { immediate: true },
);

function onRenameInput(event: Event): void {
  emit("update:renamingValue", (event.target as HTMLInputElement).value);
}

function onGroupClick(node: ScratchGroupNode): void {
  if (isRenaming.value) return;
  emit("selectGroup", node.id);
  emit("toggleGroup", node.id);
}

function onKeydown(event: KeyboardEvent): void {
  if (isRenaming.value) return;
  if (event.key !== "Enter" && event.key !== " ") return;
  event.preventDefault();
  if (props.node.kind === "group") onGroupClick(props.node);
  else emit("openDraft", props.node.id);
}
</script>

<template>
  <div v-if="node.kind === 'group'">
    <div
      class="sol-tree-row group"
      :class="{
        'is-selected': selectedGroupId === node.id,
        'is-dragging': isDragging,
        'is-drop-target': isDropTarget,
      }"
      data-scratch-kind="group"
      :data-scratch-id="node.id"
      :style="{ paddingLeft: `${indent}px` }"
      role="button"
      tabindex="0"
      :title="node.name"
      @pointerdown="!isRenaming && emit('pointerDownNode', node, $event)"
      @click="onGroupClick(node)"
      @dblclick.stop="!isRenaming && emit('startRenameGroup', node)"
      @keydown="onKeydown"
      @contextmenu.prevent="emit('groupContextMenu', node, $event)"
    >
      <PhCaretRight
        class="size-3 shrink-0 text-muted-foreground/75 transition-transform"
        :class="node.expanded ? 'rotate-90' : ''"
        aria-hidden="true"
      />
      <PhFolderOpen
        v-if="node.expanded"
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
        aria-label="重命名分组"
        @input="onRenameInput"
        @keydown.enter.prevent.stop="emit('commitRename', node)"
        @keydown.escape.prevent.stop="emit('cancelRename')"
        @blur="emit('commitRename', node)"
        @click.stop
        @dblclick.stop
        @pointerdown.stop
      />
      <span v-else class="min-w-0 flex-1 truncate font-medium">{{ node.name }}</span>
      <button
        v-if="!isRenaming"
        type="button"
        class="sol-tree-action"
        :title="`在「${node.name}」中新建草稿`"
        @pointerdown.stop
        @click.stop="emit('createDraftIn', node.id)"
      >
        <PhPlus class="size-3" aria-hidden="true" />
      </button>
    </div>

    <div v-if="node.expanded">
      <div
        v-if="!node.children.length"
        class="sol-tree-hint"
        :style="{ paddingLeft: `${indent + 20}px` }"
      >
        空分组（可拖入草稿）
      </div>
      <ScratchTreeItem
        v-for="child in node.children"
        :key="`${child.kind}:${child.id}`"
        :node="child"
        :depth="depth + 1"
        :active-tab-id="activeTabId"
        :selected-group-id="selectedGroupId"
        :renaming-kind="renamingKind"
        :renaming-id="renamingId"
        :renaming-value="renamingValue"
        :dragging-key="draggingKey"
        :drop-group-id="dropGroupId"
        :drop-active="dropActive"
        :badge-for="badgeFor"
        :language-for="languageFor"
        @toggle-group="emit('toggleGroup', $event)"
        @select-group="emit('selectGroup', $event)"
        @create-draft-in="emit('createDraftIn', $event)"
        @open-draft="emit('openDraft', $event)"
        @pin-draft="emit('pinDraft', $event)"
        @start-rename-group="emit('startRenameGroup', $event)"
        @start-rename-draft="emit('startRenameDraft', $event)"
        @delete-draft="emit('deleteDraft', $event)"
        @group-context-menu="(target, event) => emit('groupContextMenu', target, event)"
        @draft-context-menu="(target, event) => emit('draftContextMenu', target, event)"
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
      'is-active': activeTabId === `scratch:${node.id}`,
      'is-dragging': isDragging,
    }"
    data-scratch-kind="draft"
    :data-scratch-id="node.id"
    :style="{ paddingLeft: `${indent + (depth > 0 ? 16 : 2)}px` }"
    role="button"
    tabindex="0"
    :title="node.title"
    @pointerdown="!isRenaming && emit('pointerDownNode', node, $event)"
    @click="!isRenaming && emit('openDraft', node.id)"
    @dblclick.stop="!isRenaming && emit('pinDraft', node.id)"
    @keydown="onKeydown"
    @contextmenu.prevent="emit('draftContextMenu', node.record, $event)"
  >
    <FileTypeIcon kind="text" :language-id="draftLanguageId" :name="node.title" is-scratch />
    <input
      v-if="isRenaming"
      ref="renameInput"
      type="text"
      class="sol-inline-input"
      :value="renamingValue"
      spellcheck="false"
      aria-label="重命名草稿"
      @input="onRenameInput"
      @keydown.enter.prevent.stop="emit('commitRename', node)"
      @keydown.escape.prevent.stop="emit('cancelRename')"
      @blur="emit('commitRename', node)"
      @click.stop
      @dblclick.stop
      @pointerdown.stop
    />
    <span v-else class="sol-draft-title min-w-0 flex-1 truncate">{{ node.title }}</span>
    <span v-if="!isRenaming" class="sol-draft-tail">
      <span v-if="draftBadge" class="sol-draft-lang-pill">
        {{ draftBadge }}
      </span>
      <span class="sol-draft-actions">
        <button
          type="button"
          class="sol-tree-action"
          title="重命名 (F2)"
          @pointerdown.stop
          @click.stop="emit('startRenameDraft', node.record)"
        >
          <PhPencilSimple class="size-3" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="sol-tree-action"
          title="删除草稿"
          @pointerdown.stop
          @click.stop="emit('deleteDraft', node.record)"
        >
          <PhTrash class="size-3" aria-hidden="true" />
        </button>
      </span>
    </span>
  </div>
</template>
