<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";
import {
  Button,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "@sol/ui";
import {
  DEFAULT_PLUGIN_PREFERENCES,
  type PluginBehaviorAvailability,
  type PluginHostPreferences,
} from "@sol/core";
import { useSettings } from "@/composables/use-settings";
import { useI18n } from "@/composables/use-i18n";
import { asHostError } from "@/lib/host";

const props = defineProps<{ pluginId: string; availability: PluginBehaviorAvailability }>();
const store = useSettings();
const { t } = useI18n();
const stored = computed(
  () => store.snapshot.value?.value.pluginPreferences[props.pluginId] ?? DEFAULT_PLUGIN_PREFERENCES,
);
const baseline = ref<PluginHostPreferences>({ ...DEFAULT_PLUGIN_PREFERENCES });
const draft = ref<PluginHostPreferences>({ ...DEFAULT_PLUGIN_PREFERENCES });
const busy = ref(false);
const conflict = ref(false);
const error = ref("");
const dirty = computed(() => JSON.stringify(draft.value) !== JSON.stringify(baseline.value));
const switches = ["autoDetach", "launchAtStartup"] as const;
const idleOptions = computed(() => {
  const options = ["inherit", "immediate", "0", "1", "3", "5", "10", "30", "60"];
  const current = String(draft.value.sessionIdleMinutes);
  if (!options.includes(current)) options.push(current);
  return options;
});
let timer: ReturnType<typeof setTimeout> | undefined;

function sync(value: PluginHostPreferences): void {
  baseline.value = { ...value };
  draft.value = { ...value };
  conflict.value = false;
  error.value = "";
}
function markConflict(): void {
  clearTimeout(timer);
  conflict.value = true;
  error.value = t("settings.conflict");
}
watch(
  stored,
  (value) => {
    if (busy.value) return;
    if (!dirty.value) sync(value);
    else if (JSON.stringify(value) !== JSON.stringify(baseline.value)) markConflict();
  },
  { immediate: true },
);
onMounted(async () => {
  await store.ensureLoaded();
  if (!store.snapshot.value)
    error.value = store.error.value?.message ?? t("plugins.settingsChanged");
});
onBeforeUnmount(() => {
  clearTimeout(timer);
  if (dirty.value && !busy.value && !conflict.value) void save();
});
function schedule(): void {
  if (conflict.value) return;
  error.value = "";
  clearTimeout(timer);
  timer = setTimeout(() => void save(), 120);
}
function changeSwitch(key: (typeof switches)[number], value: boolean): void {
  draft.value[key] = value;
  schedule();
}
function changeIdle(value: unknown): void {
  draft.value.sessionIdleMinutes =
    value === "inherit" || value === "immediate" ? value : Number(value);
  schedule();
}
function disabled(key: (typeof switches)[number]): boolean {
  return busy.value || !store.snapshot.value || !props.availability[key];
}
async function save(): Promise<void> {
  clearTimeout(timer);
  if (busy.value || !dirty.value || conflict.value) return;
  busy.value = true;
  error.value = "";
  const submitted = { ...draft.value };
  try {
    const idle = submitted.sessionIdleMinutes;
    if (
      idle !== "inherit" &&
      idle !== "immediate" &&
      (!Number.isInteger(idle) || idle < 0 || idle > 1440)
    )
      throw new Error(t("plugins.behavior.invalidIdle"));
    await store.ensureLoaded();
    const current = store.snapshot.value;
    if (!current) throw store.error.value ?? new Error(t("plugins.settingsChanged"));
    if (JSON.stringify(stored.value) !== JSON.stringify(baseline.value)) {
      markConflict();
      return;
    }
    const value = structuredClone(toRaw(current.value));
    value.pluginPreferences[props.pluginId] = submitted;
    await store.save(value, current.revision);
    if (JSON.stringify(stored.value) !== JSON.stringify(submitted)) markConflict();
    else sync(submitted);
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") markConflict();
    else error.value = issue.message;
  } finally {
    busy.value = false;
  }
}
async function reload(): Promise<void> {
  busy.value = true;
  await store.load();
  if (store.error.value) error.value = store.error.value.message;
  else sync(stored.value);
  busy.value = false;
}
</script>

<template>
  <div class="sol-settings-rows">
    <div
      v-if="error"
      role="alert"
      class="flex items-start justify-between gap-3 px-3 py-3 text-xs text-destructive"
    >
      <span>{{ error }}</span>
      <Button
        type="button"
        variant="outline"
        size="sm"
        :disabled="busy"
        @click="conflict || !store.snapshot.value ? reload() : save()"
      >
        {{ t(conflict || !store.snapshot.value ? "settings.reload" : "plugins.behavior.retry") }}
      </Button>
    </div>
    <label
      v-for="key in switches"
      :key="key"
      class="flex items-center justify-between gap-4 px-3 py-3"
    >
      <span>
        <span class="block text-sm">{{ t("plugins.behavior." + key) }}</span>
        <span
          :id="'behavior-' + pluginId + '-' + key"
          class="mt-0.5 block text-xs leading-5 text-muted-foreground"
        >
          {{ t("plugins.behavior." + key + (!availability[key] ? "Unavailable" : "Hint")) }}
        </span>
      </span>
      <Switch
        :model-value="draft[key]"
        :aria-label="t('plugins.behavior.' + key)"
        :aria-describedby="'behavior-' + pluginId + '-' + key"
        :disabled="disabled(key)"
        @update:model-value="(value: boolean) => changeSwitch(key, value)"
      />
    </label>
    <label class="flex flex-wrap items-center justify-between gap-4 px-3 py-3 text-sm">
      <span class="min-w-0 flex-1">
        <span class="block">{{ t("plugins.behavior.idleSelect") }}</span>
        <span
          :id="'behavior-' + pluginId + '-idle-hint'"
          class="mt-0.5 block text-xs leading-5 text-muted-foreground"
          >{{ t("plugins.behavior.idleHint") }}</span
        >
      </span>
      <Select
        :model-value="String(draft.sessionIdleMinutes)"
        :disabled="busy || !store.snapshot.value"
        @update:model-value="changeIdle"
      >
        <SelectTrigger
          class="h-8 w-44 max-w-full"
          :aria-label="t('plugins.behavior.idleSelect')"
          :aria-describedby="'behavior-' + pluginId + '-idle-hint'"
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem v-for="option in idleOptions" :key="option" :value="option">
            {{
              option === "inherit"
                ? t("plugins.behavior.inherit")
                : option === "immediate"
                  ? t("plugins.behavior.idleImmediate")
                  : option === "0"
                    ? t("plugins.behavior.idleNever")
                    : t("plugins.behavior.idleMinutes", { minutes: option })
            }}
          </SelectItem>
        </SelectContent>
      </Select>
    </label>
  </div>
</template>
