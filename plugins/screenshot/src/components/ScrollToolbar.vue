<script setup lang="ts">
import { isMac } from "../lib/platform";
import {
  PhCheck as CheckIcon,
  PhDownloadSimple as SaveIcon,
  PhPauseCircle as PauseIcon,
  PhPlayCircle as PlayIcon,
  PhX as CancelIcon,
} from "@phosphor-icons/vue";

export type ScrollPhase = "idle" | "ready" | "waiting" | "capturing" | "paused";
export type ScrollMode = "manual" | "auto";

defineProps<{
  scrollPhase: ScrollPhase;
  scrollMode: ScrollMode;
  busy: boolean;
  canOutput: boolean;
  stylePos: { left: string; top: string };
}>();

const saveShortcut = isMac ? "⌘S" : "Ctrl+S";

const emit = defineEmits<{
  (e: "update:scrollMode", value: ScrollMode): void;
  (e: "start"): void;
  (e: "stop"): void;
  (e: "resume"): void;
  (e: "save"): void;
  (e: "cancel"): void;
  (e: "confirm"): void;
}>();
</script>

<template>
  <div
    class="fixed z-30 flex items-center gap-1 rounded-xl border border-border bg-popover/95 px-2.5 py-1.5 text-xs text-popover-foreground shadow-2xl backdrop-blur-md select-none"
    :style="stylePos"
    @pointerdown.stop
    @dblclick.stop
    @contextmenu.prevent.stop
  >
    <!-- 手动 / 自动模式切换（未在采集中时可切换） -->
    <div
      v-if="scrollPhase === 'ready' || scrollPhase === 'paused'"
      class="mr-1 flex items-center rounded-lg bg-secondary p-0.5 text-[11px]"
    >
      <button
        type="button"
        class="rounded-md px-2 py-0.5 transition-colors"
        :class="
          scrollMode === 'manual'
            ? 'bg-primary font-medium text-primary-foreground shadow-xs'
            : 'text-muted-foreground hover:text-foreground'
        "
        title="手动使用鼠标滚轮/翻页键控制滚动速度与位置"
        @click="emit('update:scrollMode', 'manual')"
      >
        手动
      </button>
      <button
        type="button"
        class="rounded-md px-2 py-0.5 transition-colors"
        :class="
          scrollMode === 'auto'
            ? 'bg-primary font-medium text-primary-foreground shadow-xs'
            : 'text-muted-foreground hover:text-foreground'
        "
        title="自动向下滚动并拼接"
        @click="emit('update:scrollMode', 'auto')"
      >
        自动
      </button>
    </div>

    <!-- 开始滚动 / 停止滚动 / 继续滚动 -->
    <button
      v-if="scrollPhase === 'ready'"
      type="button"
      class="flex h-7 items-center gap-1.5 rounded-lg px-2 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:opacity-50"
      :disabled="busy"
      @click="emit('start')"
    >
      <PlayIcon :size="17" />
      <span>开始滚动</span>
    </button>

    <button
      v-else-if="scrollPhase === 'waiting' || scrollPhase === 'capturing'"
      type="button"
      class="flex h-7 items-center gap-1.5 rounded-lg px-2 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:opacity-50"
      :disabled="busy"
      @click="emit('stop')"
    >
      <PauseIcon :size="17" />
      <span>停止滚动</span>
    </button>

    <button
      v-else-if="scrollPhase === 'paused'"
      type="button"
      class="flex h-7 items-center gap-1.5 rounded-lg px-2 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:opacity-50"
      :disabled="busy"
      @click="emit('resume')"
    >
      <PlayIcon :size="17" />
      <span>继续滚动</span>
    </button>

    <!-- 保存 -->
    <button
      type="button"
      class="flex h-7 w-7 items-center justify-center rounded-lg text-foreground/80 transition-colors hover:bg-accent hover:text-accent-foreground disabled:opacity-40"
      :disabled="busy || !canOutput"
      :title="`保存长截图 (${saveShortcut})`"
      @click="emit('save')"
    >
      <SaveIcon :size="16" />
    </button>

    <!-- 取消 -->
    <button
      type="button"
      class="flex h-7 w-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-destructive/12 hover:text-destructive"
      title="取消 (Esc)"
      @click="emit('cancel')"
    >
      <CancelIcon :size="16" weight="bold" />
    </button>

    <!-- 确认并复制到剪贴板 -->
    <button
      type="button"
      class="flex h-7 w-7 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-xs transition-opacity hover:opacity-90 disabled:opacity-40"
      :disabled="busy || !canOutput"
      title="确认并复制到剪贴板 (Enter)"
      @click="emit('confirm')"
    >
      <CheckIcon :size="16" weight="bold" />
    </button>
  </div>
</template>
