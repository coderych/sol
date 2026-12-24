<script setup lang="ts">
import type { Component } from "vue";
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { PhCheckCircle, PhInfo, PhWarning, PhWarningCircle, PhX } from "@phosphor-icons/vue";
import { useI18n } from "@/composables/use-i18n";
import { host, listenHost, type HostToastPayload } from "@/lib/host";

const { t } = useI18n();
const MAX_VISIBLE = 4;

const items = ref<HostToastPayload[]>([]);
const stackRef = ref<HTMLElement | null>(null);
const timers = new Map<number, ReturnType<typeof setTimeout>>();
let hideTimer: ReturnType<typeof setTimeout> | null = null;
let resizeObserver: ResizeObserver | null = null;
let unlisten: UnlistenFn | null = null;
let disposed = false;
let lastSize = { width: 0, height: 0 };

const icons: Record<HostToastPayload["tone"], Component> = {
  success: PhCheckCircle,
  warning: PhWarning,
  error: PhWarningCircle,
  info: PhInfo,
};

function clearTimer(id: number): void {
  const timer = timers.get(id);
  if (timer) {
    clearTimeout(timer);
    timers.delete(id);
  }
}

function syncWindowSize(): void {
  const el = stackRef.value;
  if (!el || items.value.length === 0) return;
  const rect = el.getBoundingClientRect();
  const width = Math.ceil(rect.width);
  const height = Math.ceil(rect.height);
  if (width <= 0 || height <= 0) return;
  if (width === lastSize.width && height === lastSize.height) return;
  lastSize = { width, height };
  void host.toastOverlayResize(width, height).catch(() => {});
}

function scheduleSync(): void {
  void nextTick(() => {
    // 隐藏窗口在 macOS WKWebView 下可能暂停 rAF，先同步测量一次，再在下一宏任务兜底校准。
    syncWindowSize();
    setTimeout(() => syncWindowSize(), 0);
  });
}

function dismiss(id: number): void {
  clearTimer(id);
  const next = items.value.filter((entry) => entry.id !== id);
  if (next.length === items.value.length) return;
  items.value = next;
  if (next.length === 0) {
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      hideTimer = null;
      if (items.value.length === 0) {
        lastSize = { width: 0, height: 0 };
        void host.toastOverlayHide().catch(() => {});
      }
    }, 220);
  } else {
    scheduleSync();
  }
}

function push(payload: HostToastPayload): void {
  if (!payload?.message?.trim() && !payload?.title?.trim()) return;
  if (hideTimer) {
    clearTimeout(hideTimer);
    hideTimer = null;
  }
  while (items.value.length >= MAX_VISIBLE) {
    const oldest = items.value[0];
    if (oldest) {
      clearTimer(oldest.id);
      items.value = items.value.slice(1);
    }
  }
  items.value = [...items.value, payload];
  if (payload.duration !== 0) {
    const duration = payload.duration > 0 ? payload.duration : 3500;
    timers.set(
      payload.id,
      setTimeout(() => dismiss(payload.id), duration),
    );
  }
  scheduleSync();
}

onMounted(async () => {
  document.documentElement.style.background = "transparent";
  document.body.style.background = "transparent";
  if (stackRef.value && typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(() => syncWindowSize());
    resizeObserver.observe(stackRef.value);
  }
  const stop = await listenHost<HostToastPayload>("toast:push", push);
  if (disposed) {
    stop();
    return;
  }
  unlisten = stop;
  const pending = await host.toastOverlayReady().catch(() => [] as HostToastPayload[]);
  if (disposed) return;
  for (const item of pending) {
    push(item);
  }
});

onBeforeUnmount(() => {
  disposed = true;
  if (hideTimer) clearTimeout(hideTimer);
  for (const timer of timers.values()) clearTimeout(timer);
  timers.clear();
  resizeObserver?.disconnect();
  unlisten?.();
  unlisten = null;
});
</script>

<template>
  <div class="toast-stage">
    <div ref="stackRef" class="toast-stack" aria-live="polite">
      <TransitionGroup name="toast">
        <div
          v-for="item in items"
          :key="item.id"
          class="toast-card"
          data-elevated
          :class="[
            `is-${item.tone}`,
            { 'has-title': Boolean(item.title), 'has-message': Boolean(item.message) },
          ]"
          :role="item.tone === 'error' ? 'alert' : 'status'"
        >
          <component :is="icons[item.tone]" class="toast-icon" weight="fill" aria-hidden="true" />
          <div class="toast-body">
            <div v-if="item.title" class="toast-title">{{ item.title }}</div>
            <div v-if="item.message" class="toast-message">{{ item.message }}</div>
          </div>
          <button
            v-if="item.duration === 0"
            type="button"
            class="toast-close"
            :aria-label="t('common.dismiss')"
            @click="dismiss(item.id)"
          >
            <PhX class="size-3.5" aria-hidden="true" />
          </button>
        </div>
      </TransitionGroup>
    </div>
  </div>
</template>

<style scoped>
.toast-stage {
  position: fixed;
  inset: 0;
  background: transparent;
  overflow: hidden;
  pointer-events: none;
  user-select: none;
}

.toast-stack {
  position: fixed;
  top: 0;
  right: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 8px;
  padding: 10px;
  width: max-content;
  max-width: 380px;
}

.toast-card {
  --toast-success: oklch(0.56 0.16 148);
  --toast-warning: oklch(0.66 0.16 68);
  display: flex;
  align-items: center;
  gap: 8px;
  width: max-content;
  max-width: 360px;
  padding: 9px 14px;
  border: 1px solid var(--border);
  border-radius: var(--card-radius, 10px);
  background: var(--popover, var(--card));
  color: var(--popover-foreground, var(--foreground));
  box-shadow:
    0 8px 24px -6px rgb(0 0 0 / 0.24),
    0 2px 6px -1px rgb(0 0 0 / 0.12);
  font-size: 13px;
  line-height: 1.45;
  pointer-events: auto;
}

:global(.dark) .toast-card {
  --toast-success: oklch(0.74 0.15 148);
  --toast-warning: oklch(0.78 0.15 72);
}

.toast-card.has-title {
  align-items: flex-start;
  padding: 10px 14px;
}

.toast-card.has-title:not(.has-message) {
  align-items: center;
}

.toast-card.has-title:not(.has-message) .toast-icon {
  margin-top: 0;
}

.toast-card.has-title:not(.has-message) .toast-title {
  margin-bottom: 0;
}

.toast-card.is-success .toast-icon {
  color: var(--toast-success);
}

.toast-card.is-warning {
  border-color: color-mix(in srgb, var(--toast-warning) 45%, var(--border));
}

.toast-card.is-warning .toast-icon {
  color: var(--toast-warning);
}

.toast-close {
  display: grid;
  width: 20px;
  height: 20px;
  flex-shrink: 0;
  place-items: center;
  margin-left: 2px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
}

.toast-close:hover {
  background: var(--muted);
  color: var(--foreground);
}

.toast-card.is-error {
  border-color: color-mix(in srgb, var(--destructive) 55%, var(--border));
}

.toast-card.is-error .toast-icon {
  color: var(--destructive);
}

.toast-card.is-info .toast-icon {
  color: var(--muted-foreground);
}

.toast-icon {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
}

.toast-card.has-title .toast-icon {
  margin-top: 2px;
}

.toast-body {
  max-width: 310px;
}

.toast-title {
  font-weight: 600;
  color: var(--foreground);
  margin-bottom: 2px;
  overflow-wrap: break-word;
}

.toast-message {
  color: var(--foreground);
  white-space: pre-wrap;
  overflow-wrap: break-word;
}

.toast-card.has-title .toast-message {
  font-size: 12px;
  color: var(--muted-foreground);
}

.toast-enter-active,
.toast-leave-active {
  transition:
    opacity var(--motion-duration, 180ms) var(--motion-easing, ease-out),
    transform var(--motion-duration, 180ms) var(--motion-easing, ease-out);
}

.toast-enter-from,
.toast-leave-to {
  opacity: 0;
  transform: translateY(-6px);
}
</style>
