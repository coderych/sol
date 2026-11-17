<script setup lang="ts">
import type { ClipboardHistorySettings } from "@sol/core";
import { Input } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{ draft: ClipboardHistorySettings }>();
const { t } = useI18n();
const fields: { key: keyof ClipboardHistorySettings; label: string; max: number; unit: number }[] =
  [
    { key: "maxItems", label: "general.clipboardHistoryItems", max: 10000, unit: 1 },
    { key: "retentionDays", label: "general.clipboardHistoryDays", max: 3650, unit: 1 },
    {
      key: "maxTotalFileBytes",
      label: "general.clipboardHistoryTotal",
      max: 8192,
      unit: 1024 * 1024,
    },
    { key: "maxFileBytes", label: "general.clipboardHistoryFile", max: 128, unit: 1024 * 1024 },
  ];
function update(field: (typeof fields)[number], value: string | number) {
  const number = Number(value);
  if (Number.isInteger(number) && number >= 1 && number <= field.max) {
    props.draft[field.key] = number * field.unit;
  }
}
</script>

<template>
  <div>
    <h2 class="border-b border-border pb-2 text-sm font-semibold">
      {{ t("general.clipboardHistory") }}
    </h2>
    <p class="mt-1 text-xs text-muted-foreground">{{ t("general.clipboardHistoryHint") }}</p>
    <div class="mt-1">
      <div
        v-for="field in fields"
        :key="field.key"
        class="flex items-center justify-between gap-4 py-3"
      >
        <p class="text-sm">{{ t(field.label) }}</p>
        <Input
          type="number"
          min="1"
          :max="field.max"
          step="1"
          class="h-8 w-24 text-right"
          :aria-label="t(field.label)"
          :model-value="draft[field.key] / field.unit"
          @update:model-value="(value: string | number) => update(field, value)"
        />
      </div>
    </div>
  </div>
</template>
