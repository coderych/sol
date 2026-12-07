<script setup lang="ts">
import { Button, ScrollArea } from "@sol/ui";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { t } from "../../lib/i18n";
import { confirmState, settleConfirm } from "../../lib/confirm";

/**
 * 二次确认使用锚定浮层而不是整页 Dialog：
 * 有触发元素时贴着它上方展开（类似 Popover），没有锚点（例如 agent 执行命令）时
 * 贴在窗口底部居中，避免打断整个页面。
 */
const WIDTH = 360;
const MARGIN = 12;
const panel = ref<HTMLElement | null>(null);
const position = ref<{ top: number; left: number; arrow: number | null } | null>(null);

/** 命令是等宽字体，按每行可容纳的字符数估算换行行数，避免命令被裁。 */
const codeHeight = computed(() => {
  const perLine = 44;
  const lines = confirmState.code
    .split("\n")
    .reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / perLine)), 0);
  return Math.min(168, Math.max(36, lines * 18 + 16));
});

function place(): void {
  if (!confirmState.open) return;
  const height = panel.value?.offsetHeight ?? 180;
  const anchor = confirmState.anchor;
  if (anchor?.isConnected) {
    const rect = anchor.getBoundingClientRect();
    const width = Math.min(WIDTH, window.innerWidth - MARGIN * 2);
    const left = Math.min(
      window.innerWidth - width - MARGIN,
      Math.max(MARGIN, rect.left + rect.width / 2 - width / 2),
    );
    const thick = Math.min(height, window.innerHeight - MARGIN * 2);
    const above = rect.top - thick - 10;
    const top =
      above >= MARGIN ? above : Math.min(rect.bottom + 10, window.innerHeight - thick - MARGIN);
    const arrow = Math.min(width - 20, Math.max(16, rect.left + rect.width / 2 - left));
    position.value = { top, left, arrow };
    return;
  }
  const width = Math.min(WIDTH, window.innerWidth - MARGIN * 2);
  // 没有锚点（例如 agent 执行命令）时贴在输入区上方，保持视觉中心。
  position.value = {
    top: Math.max(MARGIN, window.innerHeight - height - 96),
    left: (window.innerWidth - width) / 2,
    arrow: null,
  };
}

watch(
  () => [confirmState.open, confirmState.code, confirmState.message] as const,
  async () => {
    if (!confirmState.open) return;
    position.value = null;
    await Promise.resolve();
    requestAnimationFrame(place);
  },
  { immediate: true },
);

function onKeydown(event: KeyboardEvent): void {
  if (!confirmState.open) return;
  if (event.key === "Escape") settleConfirm(false);
  if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) settleConfirm(true);
}

function onResize(): void {
  place();
}

/**
 * 锚点所在弹窗被关闭时（按钮随 portal 卸载），二次确认也必须一起消失，
 * 否则会留下一个悬空的确认浮层。
 */
let anchorObserver: MutationObserver | null = null;

function watchAnchor(): void {
  anchorObserver?.disconnect();
  const anchor = confirmState.anchor;
  if (!anchor) return;
  anchorObserver = new MutationObserver(() => {
    if (!anchor.isConnected) settleConfirm(false);
  });
  anchorObserver.observe(document.body, { childList: true, subtree: true });
}

watch(() => confirmState.anchor, watchAnchor, { immediate: true });

onMounted(() => {
  document.addEventListener("keydown", onKeydown);
  window.addEventListener("resize", onResize);
});

onBeforeUnmount(() => {
  document.removeEventListener("keydown", onKeydown);
  window.removeEventListener("resize", onResize);
  anchorObserver?.disconnect();
});
</script>

<template>
  <Teleport to="body">
    <div
      v-if="confirmState.open"
      class="pointer-events-auto fixed inset-0 z-[80]"
      @click.self="settleConfirm(false)"
    >
      <div
        ref="panel"
        class="absolute w-[360px] rounded-lg border border-border bg-popover p-4 text-popover-foreground shadow-[0_16px_40px_-12px_rgba(0,0,0,0.35)] ring-1 ring-black/5 dark:ring-white/10"
        :style="{
          top: `${position?.top ?? 0}px`,
          left: `${position?.left ?? 0}px`,
          visibility: position ? 'visible' : 'hidden',
        }"
        role="alertdialog"
        @click.stop
      >
        <p class="text-[13px] leading-[21px]">{{ confirmState.message }}</p>

        <ScrollArea
          v-if="confirmState.code"
          type="auto"
          class="mt-2 w-full rounded-md border border-border bg-muted/50"
          :style="{ height: `${codeHeight}px` }"
        >
          <pre
            class="whitespace-pre-wrap break-words px-2.5 py-2 font-mono text-[11px] leading-[18px] text-foreground/85"
            >{{ confirmState.code }}</pre>
        </ScrollArea>

        <div class="mt-3 flex items-center justify-end gap-2">
          <Button variant="ghost" size="sm" class="h-8 px-3" @click="settleConfirm(false)">
            {{ t("form.cancel") }}
          </Button>
          <Button
            :variant="confirmState.destructive ? 'destructive' : 'default'"
            size="sm"
            class="h-8 px-3"
            @click="settleConfirm(true)"
          >
            {{ confirmState.confirmLabel || t("common.confirm") }}
          </Button>
        </div>

        <span
          v-if="position?.arrow !== null && position?.arrow !== undefined"
          class="absolute -bottom-[5px] size-2.5 rotate-45 border-r border-b border-border bg-popover"
          :style="{ left: `${position.arrow - 6}px` }"
        />
      </div>
    </div>
  </Teleport>
</template>
