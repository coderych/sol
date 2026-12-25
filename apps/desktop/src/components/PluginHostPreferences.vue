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
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@sol/ui";
import { PhInfo } from "@phosphor-icons/vue";
import {
  DEFAULT_PLUGIN_PREFERENCES,
  type PluginCommand,
  type PluginBehaviorAvailability,
  type PluginHostPreferences,
} from "@sol/core";
import { useSettings } from "@/composables/use-settings";
import { useI18n } from "@/composables/use-i18n";
import { asHostError } from "@/lib/host";

const props = defineProps<{
  pluginId: string;
  availability: PluginBehaviorAvailability;
  commands: PluginCommand[];
}>();
const store = useSettings();
const { t } = useI18n();
const stored = computed(
  () => store.snapshot.value?.value.pluginPreferences[props.pluginId] ?? DEFAULT_PLUGIN_PREFERENCES,
);
const baseline = ref<PluginHostPreferences>({ ...DEFAULT_PLUGIN_PREFERENCES });
const draft = ref<PluginHostPreferences>({ ...DEFAULT_PLUGIN_PREFERENCES });
const baselineCommands = ref<Record<string, string>>({});
const draftCommands = ref<Record<string, string>>({});
const busy = ref(false);
const conflict = ref(false);
const error = ref("");
const uiCommands = computed(() => props.commands.filter((command) => command.minimizable === true));
const storedCommands = computed(() =>
  Object.fromEntries(
    uiCommands.value.map((command) => [
      command.id,
      store.snapshot.value?.value.commandPreferences[command.id]?.minimizeTo ?? "inherit",
    ]),
  ),
);
const dirty = computed(
  () =>
    JSON.stringify(draft.value) !== JSON.stringify(baseline.value) ||
    JSON.stringify(draftCommands.value) !== JSON.stringify(baselineCommands.value),
);
const switches = ["autoDetach", "launchAtStartup"] as const;
const idleOptions = computed(() => {
  const options = ["inherit", "immediate", "0", "1", "3", "5", "10", "30", "60"];
  const current = String(draft.value.sessionIdleMinutes);
  if (!options.includes(current)) options.push(current);
  return options;
});
let timer: ReturnType<typeof setTimeout> | undefined;

function sync(value: PluginHostPreferences, commands: Record<string, string>): void {
  baseline.value = { ...value };
  draft.value = { ...value };
  baselineCommands.value = { ...commands };
  draftCommands.value = { ...commands };
  conflict.value = false;
  error.value = "";
}
function markConflict(): void {
  clearTimeout(timer);
  conflict.value = true;
  error.value = t("settings.conflict");
}
watch(
  [stored, storedCommands],
  ([value, commands]) => {
    if (busy.value) return;
    if (!dirty.value) sync(value, commands);
    else if (
      JSON.stringify(value) !== JSON.stringify(baseline.value) ||
      JSON.stringify(commands) !== JSON.stringify(baselineCommands.value)
    )
      markConflict();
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
function changeMinimize(commandId: string, value: unknown): void {
  if (value === "inherit" || value === "taskbar" || value === "tray" || value === "none") {
    draftCommands.value = { ...draftCommands.value, [commandId]: value };
    schedule();
  }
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
  const submittedCommands = { ...draftCommands.value };
  let retry = false;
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
    if (
      JSON.stringify(stored.value) !== JSON.stringify(baseline.value) ||
      JSON.stringify(storedCommands.value) !== JSON.stringify(baselineCommands.value)
    ) {
      markConflict();
      return;
    }
    const value = structuredClone(toRaw(current.value));
    value.pluginPreferences[props.pluginId] = submitted;
    for (const command of uiCommands.value) {
      const minimizeTo = (submittedCommands[command.id] ?? "inherit") as
        | "inherit"
        | "taskbar"
        | "tray"
        | "none";
      if (minimizeTo !== "inherit" || value.commandPreferences[command.id]) {
        value.commandPreferences[command.id] = {
          ...value.commandPreferences[command.id],
          enabled: value.commandPreferences[command.id]?.enabled ?? true,
          minimizeTo,
        };
      }
    }
    await store.save(value, current.revision);
    if (
      JSON.stringify(stored.value) !== JSON.stringify(submitted) ||
      JSON.stringify(storedCommands.value) !== JSON.stringify(submittedCommands)
    ) {
      markConflict();
    } else {
      baseline.value = submitted;
      baselineCommands.value = submittedCommands;
      conflict.value = false;
      error.value = "";
      // 保存期间产生的后续编辑不能被已提交的快照覆盖，保存结束后继续提交。
      retry =
        JSON.stringify(draft.value) !== JSON.stringify(submitted) ||
        JSON.stringify(draftCommands.value) !== JSON.stringify(submittedCommands);
      if (!retry) sync(submitted, submittedCommands);
    }
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") markConflict();
    else error.value = issue.message;
  } finally {
    busy.value = false;
    if (retry) schedule();
  }
}
async function reload(): Promise<void> {
  busy.value = true;
  await store.load();
  if (store.error.value) error.value = store.error.value.message;
  else sync(stored.value, storedCommands.value);
  busy.value = false;
}
</script>

<template>
  <div class="p-3">
    <div class="grid gap-y-2.5">
      <div
        v-if="error"
        role="alert"
        class="flex items-start justify-between gap-3 text-xs text-destructive"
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
        class="flex min-h-8 items-center justify-between gap-4"
      >
        <span class="flex min-w-0 items-center gap-1.5">
          <span class="text-sm">{{ t("plugins.behavior." + key) }}</span>
          <Tooltip>
            <TooltipTrigger as-child>
              <span
                tabindex="0"
                class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                :aria-label="
                  t('plugins.behavior.' + key + (!availability[key] ? 'Unavailable' : 'Hint'))
                "
              >
                <PhInfo class="size-3.5" aria-hidden="true" />
              </span>
            </TooltipTrigger>
            <TooltipContent side="top" align="start" :collision-padding="12" class="max-w-64">
              {{ t("plugins.behavior." + key + (!availability[key] ? "Unavailable" : "Hint")) }}
            </TooltipContent>
          </Tooltip>
        </span>
        <Switch
          :model-value="draft[key]"
          :aria-label="t('plugins.behavior.' + key)"
          :disabled="disabled(key)"
          @update:model-value="(value: boolean) => changeSwitch(key, value)"
        />
      </label>
      <label
        v-for="command in uiCommands"
        :key="command.id"
        class="flex min-h-8 items-center justify-between gap-4 text-sm"
      >
        <span class="flex min-w-0 flex-1 items-center gap-1.5">
          <span class="truncate">{{ command.name }}</span>
          <Tooltip>
            <TooltipTrigger as-child>
              <span
                tabindex="0"
                class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                :aria-label="t('plugins.behavior.minimizeHint')"
              >
                <PhInfo class="size-3.5" aria-hidden="true" />
              </span>
            </TooltipTrigger>
            <TooltipContent side="top" align="start" :collision-padding="12" class="max-w-64">
              {{ t("plugins.behavior.minimizeHint") }}
            </TooltipContent>
          </Tooltip>
        </span>
        <Select
          :model-value="draftCommands[command.id] ?? 'inherit'"
          :disabled="busy || !store.snapshot.value"
          @update:model-value="(value: unknown) => changeMinimize(command.id, value)"
        >
          <SelectTrigger
            class="w-44 max-w-full"
            :aria-label="t('plugins.behavior.minimizeFor', { command: command.name })"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent position="popper" align="end" :side-offset="4">
            <SelectItem value="inherit">{{ t("plugins.behavior.minimizeInherit") }}</SelectItem>
            <SelectItem value="taskbar">{{ t("plugins.behavior.minimizeTaskbar") }}</SelectItem>
            <SelectItem value="tray">{{ t("plugins.behavior.minimizeTray") }}</SelectItem>
            <SelectItem value="none">{{ t("plugins.behavior.minimizeNone") }}</SelectItem>
          </SelectContent>
        </Select>
      </label>
      <label class="flex min-h-8 items-center justify-between gap-4 text-sm">
        <span class="min-w-0 flex-1">
          <span class="block">{{ t("plugins.behavior.idleSelect") }}</span>
        </span>
        <Select
          :model-value="String(draft.sessionIdleMinutes)"
          :disabled="busy || !store.snapshot.value"
          @update:model-value="changeIdle"
        >
          <SelectTrigger class="w-44 max-w-full" :aria-label="t('plugins.behavior.idleSelect')">
            <SelectValue />
          </SelectTrigger>
          <SelectContent
            position="popper"
            side="top"
            align="end"
            :side-offset="4"
            :avoid-collisions="false"
            class="max-h-none! overflow-y-visible!"
          >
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
  </div>
</template>
