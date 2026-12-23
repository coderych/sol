<script setup lang="ts">
import {
  PhArrowDown,
  PhArrowUp,
  PhCopy,
  PhDotsSixVertical,
  PhPlus,
  PhTrash,
} from "@phosphor-icons/vue";
import type { BlockKindTarget } from "../../lib/marktext-rules.js";

export type BlockHandleAction =
  | "insert-before"
  | "insert-after"
  | "duplicate"
  | "move-up"
  | "move-down"
  | "delete";

defineProps<{
  top: number;
  left: number;
  badge: string;
  menuOpen: boolean;
  canMoveUp: boolean;
  canMoveDown: boolean;
}>();

const emit = defineEmits<{
  "quick-add": [];
  "toggle-menu": [];
  "start-drag": [event: PointerEvent];
  "turn-into": [kind: BlockKindTarget];
  action: [kind: BlockHandleAction];
}>();

const turnTargets: Array<{ label: string; kind: BlockKindTarget; hint: string }> = [
  { label: "正文", kind: "paragraph", hint: "¶" },
  { label: "标题 1", kind: "h1", hint: "#" },
  { label: "标题 2", kind: "h2", hint: "##" },
  { label: "标题 3", kind: "h3", hint: "###" },
  { label: "无序列表", kind: "ul", hint: "-" },
  { label: "有序列表", kind: "ol", hint: "1." },
  { label: "任务列表", kind: "task", hint: "[ ]" },
  { label: "引用", kind: "quote", hint: ">" },
  { label: "代码块", kind: "code", hint: "```" },
];
</script>

<template>
  <div class="sol-block-gutter" :style="{ top: `${top}px`, left: `${left}px` }" @mousedown.prevent>
    <button
      type="button"
      class="sol-gutter-btn"
      title="在下方插入块"
      aria-label="在下方插入块"
      @click="emit('quick-add')"
    >
      <PhPlus class="size-3" aria-hidden="true" />
    </button>
    <button
      type="button"
      class="sol-gutter-handle"
      :class="{ 'is-open': menuOpen }"
      title="点击打开块菜单 · 拖拽调整顺序"
      aria-label="块操作菜单"
      @pointerdown="emit('start-drag', $event)"
      @click="emit('toggle-menu')"
    >
      <span v-if="badge" class="sol-gutter-badge">{{ badge }}</span>
      <PhDotsSixVertical v-else class="size-3.5" aria-hidden="true" />
    </button>

    <div v-if="menuOpen" class="sol-block-popover" role="menu" @pointerdown.stop>
      <div class="sol-block-section-title">转换为</div>
      <div class="sol-block-turn-grid">
        <button
          v-for="target in turnTargets"
          :key="target.kind"
          type="button"
          class="sol-block-turn-btn"
          role="menuitem"
          @click="emit('turn-into', target.kind)"
        >
          <span class="sol-block-turn-hint">{{ target.hint }}</span>
          <span>{{ target.label }}</span>
        </button>
      </div>
      <div class="sol-block-divider" />
      <button
        type="button"
        class="sol-block-action-item"
        role="menuitem"
        @click="emit('action', 'insert-before')"
      >
        <PhPlus class="size-3.5" aria-hidden="true" />
        <span>在上方插入空行</span>
      </button>
      <button
        type="button"
        class="sol-block-action-item"
        role="menuitem"
        @click="emit('action', 'insert-after')"
      >
        <PhPlus class="size-3.5" aria-hidden="true" />
        <span>在下方插入空行</span>
      </button>
      <button
        type="button"
        class="sol-block-action-item"
        role="menuitem"
        @click="emit('action', 'duplicate')"
      >
        <PhCopy class="size-3.5" aria-hidden="true" />
        <span>复制块</span>
      </button>
      <button
        type="button"
        class="sol-block-action-item"
        :disabled="!canMoveUp"
        role="menuitem"
        @click="emit('action', 'move-up')"
      >
        <PhArrowUp class="size-3.5" aria-hidden="true" />
        <span>上移</span>
      </button>
      <button
        type="button"
        class="sol-block-action-item"
        :disabled="!canMoveDown"
        role="menuitem"
        @click="emit('action', 'move-down')"
      >
        <PhArrowDown class="size-3.5" aria-hidden="true" />
        <span>下移</span>
      </button>
      <div class="sol-block-divider" />
      <button
        type="button"
        class="sol-block-action-item is-danger"
        role="menuitem"
        @click="emit('action', 'delete')"
      >
        <PhTrash class="size-3.5" aria-hidden="true" />
        <span>删除块</span>
      </button>
    </div>
  </div>
</template>
