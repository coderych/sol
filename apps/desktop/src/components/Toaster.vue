<script setup lang="ts">
import type { Component } from "vue";
import { PhCheckCircle, PhInfo, PhWarning, PhWarningCircle, PhX } from "@phosphor-icons/vue";
import { useI18n } from "@/composables/use-i18n";
import { dismissToast, useToasts, type ToastTone } from "@/composables/use-toast";

const { t } = useI18n();
const { items } = useToasts();
const icons: Record<ToastTone, Component> = {
  success: PhCheckCircle,
  warning: PhWarning,
  error: PhWarningCircle,
  info: PhInfo,
};
</script>

<template>
  <div class="toaster" aria-live="polite">
    <TransitionGroup name="toast">
      <div
        v-for="item in items"
        :key="item.id"
        class="toast"
        :class="`is-${item.tone}`"
        :role="item.tone === 'error' ? 'alert' : 'status'"
      >
        <component :is="icons[item.tone]" class="toast-icon" aria-hidden="true" />
        <span class="toast-text">{{ item.message }}</span>
        <button
          type="button"
          class="toast-close"
          :aria-label="t('common.dismiss')"
          @click="dismissToast(item.id)"
        >
          <PhX class="size-3.5" aria-hidden="true" />
        </button>
      </div>
    </TransitionGroup>
  </div>
</template>

<style scoped>
.toaster {
  position: fixed;
  right: 16px;
  bottom: 16px;
  z-index: 100;
  display: flex;
  width: min(360px, calc(100vw - 32px));
  flex-direction: column;
  gap: 8px;
  pointer-events: none;
}

.toast {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: var(--card-radius);
  background: var(--card);
  color: var(--foreground);
  font-size: 12px;
  line-height: 1.5;
  pointer-events: auto;
}

.toast.is-warning .toast-icon {
  color: oklch(0.66 0.16 68);
}

.toast.is-error {
  border-color: var(--destructive);
}

.toast.is-error .toast-icon {
  color: var(--destructive);
}

.toast.is-info .toast-icon {
  color: var(--muted-foreground);
}

.toast-icon {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  margin-top: 1px;
}

.toast-text {
  min-width: 0;
  flex: 1;
  overflow-wrap: anywhere;
}

.toast-close {
  display: grid;
  width: 18px;
  height: 18px;
  flex-shrink: 0;
  place-items: center;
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

.toast-enter-active,
.toast-leave-active {
  transition:
    opacity var(--motion-duration, 250ms) var(--motion-easing, ease-out),
    transform var(--motion-duration, 250ms) var(--motion-easing, ease-out);
}

.toast-enter-from,
.toast-leave-to {
  opacity: 0;
  transform: translateY(4px);
}
</style>
