<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import {
  PhWarningCircle as CircleAlert,
  PhSlidersHorizontal as Settings2,
} from "@phosphor-icons/vue";
import { Button } from "@sol/ui";
import type { JsonObject, PluginSummary, SettingsSnapshot } from "@sol/core";
import PluginSettingsForm from "./PluginSettingsForm.vue";
import PluginHostPreferences from "./PluginHostPreferences.vue";
import PluginHttpScopes from "./PluginHttpScopes.vue";
import SettingsGroup from "./settings/SettingsGroup.vue";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";
import { hasIncompleteRequiredFields, hasVisibleFields } from "@/lib/plugin-settings-form";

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
const authBusy = ref(false);
const authError = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;
let pendingSnapshot: SettingsSnapshot<JsonObject> | undefined;
let disposed = false;
const dirty = computed(
  () => JSON.stringify(values.value) !== JSON.stringify(baseline.value.values),
);
const hasSettings = computed(() => hasVisibleFields(props.plugin.settingsForm));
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
    if (
      !disabled &&
      dirty.value &&
      !error.value &&
      !hasIncompleteRequiredFields(props.plugin.settingsForm, values.value)
    ) {
      schedule();
    }
  },
);
onBeforeUnmount(() => {
  disposed = true;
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
    if (hasIncompleteRequiredFields(props.plugin.settingsForm, value)) {
      clearTimeout(timer);
      return;
    }
    schedule();
  }
}

function handleFocusOut(event: FocusEvent): void {
  const target = event.target instanceof Element ? event.target : null;
  const related = event.relatedTarget instanceof Element ? event.relatedTarget : null;
  const sourceItem = target?.closest("[data-list-item]");
  if (sourceItem && related?.closest("[data-list-item]") === sourceItem) return;
  if (
    !saving.value &&
    !props.disabled &&
    dirty.value &&
    !conflict.value &&
    hasIncompleteRequiredFields(props.plugin.settingsForm, values.value)
  ) {
    void save();
  }
}

async function authorizeHttp(): Promise<void> {
  if (authBusy.value) return;
  authBusy.value = true;
  authError.value = "";
  try {
    await host.pluginHttpAuthorize(props.plugin.id);
    emit("saved");
  } catch (cause) {
    authError.value = asHostError(cause).message;
  } finally {
    authBusy.value = false;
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
    const editedDuringSave = JSON.stringify(values.value) !== JSON.stringify(submitted);
    if (
      !disposed &&
      dirty.value &&
      !conflict.value &&
      !props.disabled &&
      (!error.value || editedDuringSave) &&
      !hasIncompleteRequiredFields(props.plugin.settingsForm, values.value)
    ) {
      // 失败结果只对应提交时的旧值；保存期间的新修改必须重新提交。
      error.value = "";
      schedule();
    }
  }
}
</script>

<template>
  <div class="@container space-y-5" data-plugin-settings>
    <SettingsGroup :level="3" :title="t('plugins.settings')" :aria-label="t('plugins.settings')">
      <div class="sol-settings-block space-y-3">
        <fieldset
          v-if="hasSettings"
          :disabled="disabled"
          class="min-w-0"
          @focusout="handleFocusOut"
        >
          <PluginSettingsForm
            :model-value="values"
            :form="plugin.settingsForm"
            :plugin-id="plugin.id"
            @update:model-value="update($event)"
            @secret-change="receiveSnapshot"
          />
        </fieldset>
        <div v-else class="flex items-center gap-3 py-2 text-muted-foreground">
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
      </div>
      <div v-if="plugin.http" class="sol-settings-block space-y-2">
        <p class="text-xs text-muted-foreground">
          {{ t(plugin.http.authorized ? "plugins.httpAuthorized" : "plugins.httpPending") }}
        </p>
        <PluginHttpScopes :scopes="plugin.http.scopes" />
        <p v-if="plugin.http.error" role="alert" class="text-sm text-destructive">
          {{ plugin.http.error }}
        </p>
        <p v-if="authError" role="alert" class="text-sm text-destructive">{{ authError }}</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          :disabled="disabled || authBusy"
          @click="authorizeHttp"
          >{{ t("plugins.httpAuthorize") }}</Button
        >
      </div>
      <p
        v-if="plugin.settingsError"
        role="alert"
        class="sol-settings-block text-xs leading-5 text-destructive"
      >
        {{ plugin.settingsError }}
      </p>
    </SettingsGroup>
    <SettingsGroup :level="3" v-if="hasBehavior" :title="t('plugins.behavior.title')">
      <PluginHostPreferences
        :plugin-id="plugin.id"
        :availability="plugin.behaviorAvailability"
        :commands="plugin.commands"
      />
    </SettingsGroup>
  </div>
</template>
