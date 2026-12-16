<script setup lang="ts">
import type { ClipboardHistorySettings } from "@sol/core";
import { Input, Switch } from "@sol/ui";
import { computed } from "vue";
import { useI18n } from "@/composables/use-i18n";
import SettingsGroup from "./SettingsGroup.vue";
import SettingsRow from "./SettingsRow.vue";

const props = defineProps<{ draft: ClipboardHistorySettings }>();
const { t } = useI18n();

type NumericFieldKey = "maxItems" | "retentionDays" | "maxTotalFileBytes" | "maxFileBytes";
const fields: { key: NumericFieldKey; label: string; max: number; unit: number }[] = [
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

const excludedAppsText = computed(() => props.draft.excludedApps.join(", "));

function fieldMax(field: (typeof fields)[number]): number {
  if (field.key === "maxFileBytes") {
    return Math.min(field.max, Math.floor(props.draft.maxTotalFileBytes / field.unit));
  }
  return field.max;
}

function update(field: (typeof fields)[number], value: string | number) {
  const text = typeof value === "number" ? String(value) : value.trim();
  if (!text) return;
  const number = Number(text);
  const max = fieldMax(field);
  if (!Number.isInteger(number) || number < 1 || number > max) return;
  const next = number * field.unit;
  props.draft[field.key] = next;
  if (field.key === "maxTotalFileBytes" && props.draft.maxFileBytes > next) {
    props.draft.maxFileBytes = next;
  }
}

function updateExcludedApps(value: string | number) {
  const raw = String(value);
  const parsed = Array.from(
    new Set(
      raw
        .split(/[,，\n]/)
        .map((item) => item.trim().toLowerCase())
        .filter((item) => item.length > 0 && item.length <= 128),
    ),
  ).slice(0, 64);
  props.draft.excludedApps = parsed;
}
</script>

<template>
  <SettingsGroup :title="t('general.clipboardHistory')">
    <SettingsRow :label="t('general.clipboardHistoryEnabled')">
      <Switch
        :model-value="draft.enabled"
        :aria-label="t('general.clipboardHistoryEnabled')"
        @update:model-value="(value: boolean) => (draft.enabled = value)"
      />
    </SettingsRow>
    <SettingsRow v-for="field in fields" :key="field.key" :label="t(field.label)">
      <Input
        type="number"
        min="1"
        :max="fieldMax(field)"
        step="1"
        class="h-8 w-24 text-right tabular-nums"
        :aria-label="t(field.label)"
        :model-value="draft[field.key] / field.unit"
        @update:model-value="(value: string | number) => update(field, value)"
      />
    </SettingsRow>
    <SettingsRow :label="t('general.clipboardHistoryExcludedApps')">
      <Input
        type="text"
        class="h-8 w-56"
        :aria-label="t('general.clipboardHistoryExcludedApps')"
        :placeholder="t('general.clipboardHistoryExcludedAppsPlaceholder')"
        :model-value="excludedAppsText"
        @change="(event: Event) => updateExcludedApps((event.target as HTMLInputElement).value)"
      />
    </SettingsRow>
  </SettingsGroup>
</template>
