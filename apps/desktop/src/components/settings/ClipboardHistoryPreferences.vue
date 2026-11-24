<script setup lang="ts">
import type { ClipboardHistorySettings } from "@sol/core";
import { Input } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import SettingsGroup from "./SettingsGroup.vue";
import SettingsRow from "./SettingsRow.vue";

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
  <SettingsGroup
    :title="t('general.clipboardHistory')"
    :description="t('general.clipboardHistoryHint')"
  >
    <SettingsRow v-for="field in fields" :key="field.key" :label="t(field.label)">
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
    </SettingsRow>
  </SettingsGroup>
</template>
