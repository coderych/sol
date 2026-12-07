<script setup lang="ts">
import type { Component } from "vue";
import { PhCheckCircle, PhInfo, PhWarningCircle, PhX } from "@phosphor-icons/vue";
import { Button } from "@sol/ui";
import { computed } from "vue";
import { t } from "../../lib/i18n";
import { dismissToast, useToasts, type ToastTone } from "../../lib/toast";

const { items } = useToasts();
const icons: Record<ToastTone, Component> = {
  success: PhCheckCircle,
  error: PhWarningCircle,
  info: PhInfo,
};
const titles = computed<Record<ToastTone, string>>(() => ({
  success: t("toast.title.success"),
  error: t("toast.title.error"),
  info: t("toast.title.info"),
}));
</script>

<template>
  <div
    class="pointer-events-none fixed bottom-4 right-4 z-[120] flex w-[min(380px,calc(100vw-32px))] flex-col gap-2"
    aria-live="polite"
  >
    <TransitionGroup
      enter-active-class="transition duration-150 ease-out"
      enter-from-class="translate-y-2 opacity-0"
      leave-active-class="transition duration-100 ease-in"
      leave-to-class="translate-y-1 opacity-0"
    >
      <div
        v-for="item in items"
        :key="item.id"
        class="pointer-events-auto flex items-start gap-3 rounded-xl border border-border bg-popover p-3 text-popover-foreground shadow-lg"
        :role="item.tone === 'error' ? 'alert' : 'status'"
      >
        <component
          :is="icons[item.tone]"
          class="mt-0.5 size-4 shrink-0"
          :class="
            item.tone === 'error'
              ? 'text-destructive'
              : item.tone === 'success'
                ? 'text-emerald-600 dark:text-emerald-400'
                : 'text-muted-foreground'
          "
          aria-hidden="true"
        />
        <div class="min-w-0 flex-1">
          <p class="text-xs font-semibold leading-4">{{ titles[item.tone] }}</p>
          <p class="mt-0.5 whitespace-pre-wrap break-words text-[13px] leading-5">
            {{ item.message }}
          </p>
        </div>
        <Button
          variant="ghost"
          size="icon-xs"
          class="shrink-0 text-muted-foreground"
          :aria-label="t('common.dismiss')"
          @click="dismissToast(item.id)"
        >
          <PhX class="size-3" />
        </Button>
      </div>
    </TransitionGroup>
  </div>
</template>
