<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import {
  PhWarningCircle as CircleAlert,
  PhSlidersHorizontal as Settings2,
} from "@phosphor-icons/vue";
import { Button } from "@sol/ui";
import type { JsonObject, PluginSummary, SettingsSnapshot } from "@sol/core";
import PluginSettingsField from "./PluginSettingsField.vue";
import PluginHostPreferences from "./PluginHostPreferences.vue";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";

const props = defineProps<{ plugin: PluginSummary; disabled: boolean }>();
const emit = defineEmits<{ saved: [] }>();
const { t } = useI18n();
function copyValues(value: JsonObject): JsonObject {
  return JSON.parse(JSON.stringify(value)) as JsonObject;
}
const baseline = ref(props.plugin.settings);
const values = ref<JsonObject>(copyValues(props.plugin.settings.values));
const saving = ref(false);
const conflict = ref(false);
const error = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;
let pendingSnapshot: SettingsSnapshot<JsonObject> | undefined;
const dirty = computed(
  () => JSON.stringify(values.value) !== JSON.stringify(baseline.value.values),
);
const hasSettings = computed(
  () => Object.keys((props.plugin.settingsSchema.properties ?? {}) as JsonObject).length > 0,
);
const hasBehavior = computed(
  () =>
    !props.plugin.uninstallPending &&
    props.plugin.commands.some((command) => command.type === "ui"),
);

function sync(snapshot: SettingsSnapshot<JsonObject>): void {
  baseline.value = snapshot;
  values.value = copyValues(snapshot.values);
  conflict.value = false;
  error.value = "";
}

function markConflict(): void {
  clearTimeout(timer);
  conflict.value = true;
  error.value = t("plugins.settingsChanged");
}

function receiveSnapshot(snapshot: SettingsSnapshot<JsonObject>): void {
  if (snapshot.revision <= baseline.value.revision) return;
  if (saving.value) {
    if (!pendingSnapshot || snapshot.revision > pendingSnapshot.revision)
      pendingSnapshot = snapshot;
  } else if (JSON.stringify(snapshot.values) === JSON.stringify(baseline.value.values)) {
    baseline.value = snapshot;
  } else if (!dirty.value) sync(snapshot);
  else markConflict();
}

watch(() => props.plugin.settings, receiveSnapshot);
watch(
  () => props.disabled,
  (disabled) => {
    if (!disabled && dirty.value && !error.value) schedule();
  },
);
onBeforeUnmount(() => {
  clearTimeout(timer);
  if (dirty.value && !error.value) void save();
});

function schedule(): void {
  clearTimeout(timer);
  if (!conflict.value) timer = setTimeout(() => void save(), 300);
}

function update(value: JsonObject): void {
  values.value = value;
  if (!conflict.value) {
    error.value = "";
    schedule();
  }
}

async function reload(): Promise<void> {
  clearTimeout(timer);
  saving.value = true;
  try {
    const plugin = (await host.pluginsList()).find((plugin) => plugin.id === props.plugin.id);
    if (!plugin) throw new Error(t("plugins.settingsChanged"));
    sync(plugin.settings);
    emit("saved");
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    saving.value = false;
    if (pendingSnapshot) receiveSnapshot(pendingSnapshot);
    pendingSnapshot = undefined;
  }
}

async function save(): Promise<void> {
  clearTimeout(timer);
  if (saving.value || props.disabled || !dirty.value || conflict.value) return;
  saving.value = true;
  error.value = "";
  const submitted = copyValues(values.value);
  try {
    const snapshot = await host.pluginSettingsSave(
      props.plugin.id,
      submitted,
      baseline.value.revision,
    );
    baseline.value = snapshot;
    if (JSON.stringify(values.value) === JSON.stringify(submitted)) {
      values.value = copyValues(snapshot.values);
    }
    emit("saved");
  } catch (cause) {
    const issue = asHostError(cause);
    error.value = issue.message;
    if (issue.code === "CONFLICT") {
      try {
        const plugin = (await host.pluginsList()).find((plugin) => plugin.id === props.plugin.id);
        if (
          plugin &&
          plugin.settings.revision > baseline.value.revision &&
          JSON.stringify(plugin.settings.values) === JSON.stringify(baseline.value.values)
        ) {
          if (!pendingSnapshot || plugin.settings.revision > pendingSnapshot.revision)
            pendingSnapshot = plugin.settings;
          error.value = "";
        } else markConflict();
      } catch {
        markConflict();
      }
    }
  } finally {
    saving.value = false;
    if (pendingSnapshot) receiveSnapshot(pendingSnapshot);
    pendingSnapshot = undefined;
    if (dirty.value && !error.value) schedule();
  }
}
</script>

<template>
  <div class="@container space-y-8" data-plugin-settings>
    <section class="space-y-3" :aria-label="t('plugins.settings')">
      <h3 class="border-b border-border pb-2 text-sm font-semibold">{{ t("plugins.settings") }}</h3>
      <fieldset v-if="hasSettings" :disabled="disabled" class="min-w-0">
        <PluginSettingsField
          :model-value="values"
          :schema="plugin.settingsSchema"
          :plugin-id="plugin.id"
          @update:model-value="update($event as JsonObject)"
          @secret-change="receiveSnapshot"
        />
      </fieldset>
      <div v-else class="flex items-center gap-3 py-6 text-muted-foreground">
        <Settings2 class="size-5 shrink-0" aria-hidden="true" />
        <p class="text-xs leading-5">{{ t("plugins.detail.noSettings") }}</p>
      </div>
      <div
        v-if="hasSettings && error"
        role="alert"
        class="flex items-start gap-2 text-xs text-destructive"
      >
        <CircleAlert class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span class="min-w-0 flex-1 leading-5">{{ error }}</span>
        <Button
          type="button"
          variant="outline"
          size="sm"
          :disabled="disabled || saving"
          @click="conflict ? reload() : save()"
          >{{ t(conflict ? "settings.reload" : "plugins.behavior.retry") }}</Button
        >
      </div>
    </section>
    <p v-if="plugin.settingsError" role="alert" class="text-xs leading-5 text-destructive">
      {{ plugin.settingsError }}
    </p>
    <section v-if="hasBehavior" class="space-y-3">
      <h3 class="border-b border-border pb-2 text-sm font-semibold">
        {{ t("plugins.behavior.title") }}
      </h3>
      <PluginHostPreferences :plugin-id="plugin.id" :availability="plugin.behaviorAvailability" />
    </section>
  </div>
</template>
