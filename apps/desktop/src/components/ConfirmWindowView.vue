<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { Button, ScrollArea } from "@sol/ui";
import { host, listenHost, type HostConfirmPayload } from "@/lib/host";

const payload = ref<HostConfirmPayload | null>(null);
const frameRef = ref<HTMLElement | null>(null);
const cancelButtonRef = ref<InstanceType<typeof Button> | null>(null);
const confirmButtonRef = ref<InstanceType<typeof Button> | null>(null);
let unlisten: UnlistenFn | null = null;
let settledId: number | null = null;
let disposed = false;

const isDestructive = computed(() => payload.value?.tone === "destructive");

const codeHeight = computed(() => {
  const code = payload.value?.code;
  if (!code) return 0;
  const perLine = 44;
  const lines = code
    .split("\n")
    .reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / perLine)), 0);
  return Math.min(180, Math.max(38, lines * 18 + 16));
});

function focusInitialButton(): void {
  const target = isDestructive.value ? cancelButtonRef.value : confirmButtonRef.value;
  const el = target?.$el as HTMLElement | undefined;
  el?.focus?.();
}

async function openDialog(next: HostConfirmPayload): Promise<void> {
  settledId = null;
  payload.value = next;
  await nextTick();
  // macOS 隐藏窗口（visible=false）的 WKWebView 会暂停 requestAnimationFrame，
  // 因此不能把 confirmDialogShow 放到 rAF 回调里，否则窗口永远不会显示并形成死锁。
  const showMeasured = (): boolean => {
    const el = frameRef.value;
    if (!el || payload.value?.id !== next.id) return true;
    const rect = el.getBoundingClientRect();
    const width = Math.ceil(rect.width);
    const height = Math.ceil(rect.height);
    if (width <= 0 || height <= 0) return false;
    void host.confirmDialogShow(next.id, width, height).finally(() => {
      focusInitialButton();
    });
    return true;
  };
  if (!showMeasured()) {
    setTimeout(() => {
      showMeasured();
    }, 0);
  }
}

function resolve(confirmed: boolean): void {
  const current = payload.value;
  if (!current || settledId === current.id) return;
  settledId = current.id;
  void host.confirmDialogResolve(current.id, confirmed).catch(() => {});
}

function onKeydown(event: KeyboardEvent): void {
  if (!payload.value) return;
  if (event.key === "Escape") {
    event.preventDefault();
    resolve(false);
    return;
  }
  if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
    event.preventDefault();
    resolve(true);
    return;
  }
  if (event.key === "Enter" && !isDestructive.value) {
    const activeTag = document.activeElement?.tagName;
    if (activeTag !== "BUTTON") {
      event.preventDefault();
      resolve(true);
    }
  }
}

onMounted(async () => {
  document.documentElement.style.background = "transparent";
  document.body.style.background = "transparent";
  document.addEventListener("keydown", onKeydown);
  const stop = await listenHost<HostConfirmPayload>("confirm:open", (next) => {
    void openDialog(next);
  });
  if (disposed) {
    stop();
    return;
  }
  unlisten = stop;
  const pending = await host.confirmDialogReady().catch(() => null);
  if (disposed) return;
  if (pending) {
    void openDialog(pending);
  }
});

onBeforeUnmount(() => {
  disposed = true;
  document.removeEventListener("keydown", onKeydown);
  unlisten?.();
  unlisten = null;
});
</script>

<template>
  <div class="confirm-stage">
    <div v-if="payload" ref="frameRef" class="confirm-frame">
      <div
        class="confirm-card"
        data-elevated
        role="alertdialog"
        aria-modal="true"
        :aria-labelledby="`confirm-title-${payload.id}`"
        :aria-describedby="`confirm-desc-${payload.id}`"
      >
        <h2 :id="`confirm-title-${payload.id}`" class="confirm-title">
          {{ payload.title }}
        </h2>
        <p :id="`confirm-desc-${payload.id}`" class="confirm-message">
          {{ payload.message }}
        </p>

        <ScrollArea
          v-if="payload.code"
          type="auto"
          class="mt-3 w-full rounded-md border border-border bg-muted/50"
          :style="{ height: `${codeHeight}px` }"
        >
          <pre
            class="whitespace-pre-wrap break-words px-2.5 py-2 font-mono text-[11.5px] leading-[18px] text-foreground/85"
            >{{ payload.code }}</pre>
        </ScrollArea>

        <div class="confirm-actions">
          <Button
            ref="cancelButtonRef"
            variant="outline"
            size="sm"
            class="h-8 px-3.5"
            @click="resolve(false)"
          >
            {{ payload.cancelLabel }}
          </Button>
          <Button
            ref="confirmButtonRef"
            :variant="isDestructive ? 'destructive' : 'default'"
            size="sm"
            class="h-8 px-3.5"
            :class="isDestructive ? 'confirm-btn-destructive' : 'confirm-btn-primary'"
            @click="resolve(true)"
          >
            {{ payload.confirmLabel }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.confirm-stage {
  width: 100vw;
  height: 100vh;
  background: transparent;
  overflow: hidden;
  user-select: none;
}

.confirm-frame {
  width: max-content;
  /* 原生窗口按外框测量，垂直两侧都预留下投影空间以保持卡片居中。 */
  padding: 70px 52px;
}

.confirm-card {
  width: 400px;
  border: 1px solid var(--border);
  border-radius: var(--card-radius, 12px);
  background: var(--popover, var(--card));
  color: var(--popover-foreground, var(--foreground));
  padding: 18px 18px 16px;
  box-shadow:
    0 18px 42px -12px rgb(0 0 0 / 0.36),
    0 4px 12px -2px rgb(0 0 0 / 0.16);
}

.confirm-title {
  margin: 0 0 6px;
  font-size: 14.5px;
  font-weight: 600;
  line-height: 1.4;
  color: var(--foreground);
  overflow-wrap: anywhere;
}

.confirm-message {
  margin: 0;
  font-size: 13px;
  line-height: 1.55;
  color: var(--muted-foreground);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.confirm-actions {
  margin-top: 16px;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
}

.confirm-btn-primary:focus-visible {
  background-color: var(--primary);
  color: var(--primary-foreground);
  border-color: var(--focus-border);
}

.confirm-btn-destructive:focus-visible {
  background-color: var(--destructive);
  color: var(--primary-foreground);
  border-color: var(--focus-border);
}
</style>
