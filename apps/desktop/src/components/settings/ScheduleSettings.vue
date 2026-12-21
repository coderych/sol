<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef } from "vue";
import type { HostScheduleTask, ScheduleRunStatus, ScheduleTaskStatus } from "@sol/core";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
  Button,
  Input,
  Switch,
} from "@sol/ui";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  PhArrowsClockwise as RefreshIcon,
  PhCaretDown as ChevronDownIcon,
  PhCaretRight as ChevronRightIcon,
  PhPlay as RunIcon,
  PhTrash as TrashIcon,
} from "@phosphor-icons/vue";
import { useI18n } from "@/composables/use-i18n";
import { showToast } from "@/composables/use-toast";
import { asHostError, host, listenHost } from "@/lib/host";
import SettingsGroup from "./SettingsGroup.vue";

const { language, t } = useI18n();

const tasks = shallowRef<HostScheduleTask[]>([]);
const loading = ref(true);
const error = ref<string | null>(null);
const filter = ref("");
const busyKey = ref("");
const expandedRuns = reactive<Record<string, boolean>>({});
let unlisten: UnlistenFn | null = null;
let disposed = false;

function taskKey(task: Pick<HostScheduleTask, "pluginId" | "code">): string {
  return `${task.pluginId}::${task.code}`;
}

async function refresh(silent = false): Promise<void> {
  if (!silent) loading.value = true;
  error.value = null;
  try {
    tasks.value = await host.schedulesList();
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    loading.value = false;
  }
}

const stats = computed(() => {
  let active = 0;
  let paused = 0;
  let finished = 0;
  for (const item of tasks.value) {
    if (item.status === "active") active += 1;
    else if (item.status === "paused") paused += 1;
    else finished += 1;
  }
  return { total: tasks.value.length, active, paused, finished };
});

const filteredTasks = computed(() => {
  const q = filter.value.trim().toLowerCase();
  if (!q) return tasks.value;
  return tasks.value.filter((task) => {
    const fields = [
      task.label,
      task.code,
      task.description ?? "",
      task.pluginName,
      task.pluginId,
      task.commandName ?? "",
      task.commandId ?? "",
      task.trigger.kind === "cron" ? task.trigger.cron : "once",
    ];
    return fields.some((f) => f.toLowerCase().includes(q));
  });
});

const dateTimeFormatter = computed(() => {
  try {
    return new Intl.DateTimeFormat(language.value, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  } catch {
    return null;
  }
});

function formatDateTime(ms?: number | null): string {
  if (ms === null || ms === undefined) return t("schedules.none");
  try {
    const formatter = dateTimeFormatter.value;
    return formatter ? formatter.format(new Date(ms)) : new Date(ms).toLocaleString();
  } catch {
    return new Date(ms).toLocaleString();
  }
}

function formatRule(task: HostScheduleTask): string {
  if (task.trigger.kind === "once") {
    return t("schedules.ruleOnce", { time: formatDateTime(task.trigger.at) });
  }
  const cron = task.trigger.cron.trim();
  if (cron === "* * * * *") {
    return t("schedules.ruleEveryMinute", { cron });
  }
  const everyN = /^\*\/(\d+) \* \* \* \*$/.exec(cron);
  if (everyN) {
    return t("schedules.ruleEveryNMinutes", { n: everyN[1]!, cron });
  }
  return t("schedules.ruleCron", { cron });
}

function formatWindow(task: HostScheduleTask): string | null {
  if (task.trigger.kind !== "cron") return null;
  const { startAt, endAt } = task.trigger;
  if (!startAt && !endAt) return null;
  return `${startAt ? formatDateTime(startAt) : "—"} → ${endAt ? formatDateTime(endAt) : "—"}`;
}

function statusBadgeClass(status: ScheduleTaskStatus): string {
  switch (status) {
    case "active":
      return "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300";
    case "paused":
      return "bg-amber-500/15 text-amber-700 dark:text-amber-300";
    case "completed":
      return "bg-sky-500/15 text-sky-700 dark:text-sky-300";
    case "expired":
      return "bg-muted text-muted-foreground";
  }
}

function statusLabel(status: ScheduleTaskStatus): string {
  switch (status) {
    case "active":
      return t("schedules.statusActive");
    case "paused":
      return t("schedules.statusPaused");
    case "completed":
      return t("schedules.statusCompleted");
    case "expired":
      return t("schedules.statusExpired");
  }
}

function runStatusClass(status: ScheduleRunStatus): string {
  switch (status) {
    case "delivered":
      return "text-emerald-600 dark:text-emerald-400";
    case "no_active_session":
      return "text-amber-600 dark:text-amber-400";
    case "error":
      return "text-destructive";
  }
}

function runStatusLabel(status: ScheduleRunStatus): string {
  switch (status) {
    case "delivered":
      return t("schedules.runStatusDelivered");
    case "no_active_session":
      return t("schedules.runStatusNoSession");
    case "error":
      return t("schedules.runStatusError");
  }
}

async function toggleEnabled(task: HostScheduleTask, enabled: boolean): Promise<void> {
  const key = taskKey(task);
  busyKey.value = key;
  try {
    await host.scheduleSetEnabled(task.pluginId, task.code, enabled);
    await refresh(true);
  } catch (cause) {
    showToast(asHostError(cause).message, "error");
  } finally {
    busyKey.value = "";
  }
}

async function runNow(task: HostScheduleTask): Promise<void> {
  const key = taskKey(task);
  busyKey.value = key;
  try {
    await host.scheduleRunNow(task.pluginId, task.code);
    await refresh(true);
  } catch (cause) {
    showToast(asHostError(cause).message, "error");
  } finally {
    busyKey.value = "";
  }
}

async function removeTask(task: HostScheduleTask): Promise<void> {
  const key = taskKey(task);
  busyKey.value = key;
  try {
    await host.scheduleRemove(task.pluginId, task.code);
    await refresh(true);
  } catch (cause) {
    showToast(asHostError(cause).message, "error");
  } finally {
    busyKey.value = "";
  }
}

async function clearRuns(task: HostScheduleTask): Promise<void> {
  const key = taskKey(task);
  busyKey.value = key;
  try {
    await host.scheduleClearRuns(task.pluginId, task.code);
    await refresh(true);
  } catch (cause) {
    showToast(asHostError(cause).message, "error");
  } finally {
    busyKey.value = "";
  }
}

onMounted(async () => {
  await refresh();
  if (disposed) return;
  const stop = await listenHost("schedules:changed", () => {
    void refresh(true);
  });
  if (disposed) {
    stop();
    return;
  }
  unlisten = stop;
});

onBeforeUnmount(() => {
  disposed = true;
  unlisten?.();
  unlisten = null;
});
</script>

<template>
  <section class="space-y-4">
    <SettingsGroup :title="t('schedules.title')" :description="t('schedules.hint')">
      <template #actions>
        <Button size="sm" variant="outline" :disabled="loading" @click="refresh()">
          <RefreshIcon class="mr-1.5 size-3.5" />
          {{ t("schedules.refresh") }}
        </Button>
      </template>

      <div class="space-y-3 p-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
            <span class="rounded-md bg-muted px-2 py-0.5">{{
              t("schedules.summaryTotal", { count: stats.total })
            }}</span>
            <span
              class="rounded-md bg-emerald-500/10 px-2 py-0.5 text-emerald-700 dark:text-emerald-300"
              >{{ t("schedules.summaryActive", { count: stats.active }) }}</span
            >
            <span
              class="rounded-md bg-amber-500/10 px-2 py-0.5 text-amber-700 dark:text-amber-300"
              >{{ t("schedules.summaryPaused", { count: stats.paused }) }}</span
            >
            <span class="rounded-md bg-muted px-2 py-0.5">{{
              t("schedules.summaryFinished", { count: stats.finished })
            }}</span>
          </div>
          <Input
            v-model="filter"
            class="h-8 w-full text-xs sm:w-64"
            :placeholder="t('schedules.searchPlaceholder')"
          />
        </div>

        <p v-if="error" class="text-xs text-destructive">{{ error }}</p>
        <p v-else-if="loading && !tasks.length" class="text-xs text-muted-foreground">
          {{ t("search.loading") }}
        </p>
        <p v-else-if="!tasks.length" class="py-4 text-center text-xs text-muted-foreground">
          {{ t("schedules.empty") }}
        </p>
        <p v-else-if="!filteredTasks.length" class="py-4 text-center text-xs text-muted-foreground">
          {{ t("schedules.emptyFiltered") }}
        </p>

        <div v-else class="space-y-3">
          <article
            v-for="task in filteredTasks"
            :key="taskKey(task)"
            class="rounded-lg border border-border/80 bg-background/60 p-3"
          >
            <div class="flex flex-wrap items-start justify-between gap-2">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <h3 class="truncate text-sm font-medium">{{ task.label }}</h3>
                  <span
                    class="rounded-full px-2 py-0.5 text-[11px] font-medium"
                    :class="statusBadgeClass(task.status)"
                  >
                    {{ statusLabel(task.status) }}
                  </span>
                  <span
                    v-if="!task.pluginInstalled"
                    class="rounded-full bg-destructive/10 px-2 py-0.5 text-[11px] text-destructive"
                  >
                    {{ t("schedules.pluginUninstalled") }}
                  </span>
                </div>
                <p class="text-xs text-muted-foreground">
                  {{ task.description || task.label }}
                </p>
              </div>

              <div class="flex items-center gap-2">
                <Switch
                  v-if="task.status === 'active' || task.status === 'paused'"
                  :model-value="task.enabled"
                  :disabled="busyKey === taskKey(task)"
                  :aria-label="task.label"
                  @update:model-value="(val) => toggleEnabled(task, Boolean(val))"
                />
                <Button
                  size="sm"
                  variant="outline"
                  class="h-7 px-2 text-xs"
                  :disabled="busyKey === taskKey(task) || !task.pluginInstalled"
                  @click="runNow(task)"
                >
                  <RunIcon class="mr-1 size-3" />
                  {{ t("schedules.runNow") }}
                </Button>
                <AlertDialog>
                  <AlertDialogTrigger as-child>
                    <Button
                      size="sm"
                      variant="ghost"
                      class="h-7 px-2 text-xs text-destructive hover:text-destructive"
                      :aria-label="t('schedules.remove')"
                      :disabled="busyKey === taskKey(task)"
                    >
                      <TrashIcon class="size-3.5" />
                    </Button>
                  </AlertDialogTrigger>
                  <AlertDialogContent>
                    <AlertDialogHeader>
                      <AlertDialogTitle>{{ t("schedules.confirmRemoveTitle") }}</AlertDialogTitle>
                      <AlertDialogDescription>
                        {{
                          t("schedules.confirmRemoveMessage", {
                            label: task.label,
                            code: task.code,
                          })
                        }}
                      </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                      <AlertDialogCancel>{{ t("schedules.confirmCancel") }}</AlertDialogCancel>
                      <AlertDialogAction @click="removeTask(task)">
                        {{ t("schedules.confirmDelete") }}
                      </AlertDialogAction>
                    </AlertDialogFooter>
                  </AlertDialogContent>
                </AlertDialog>
              </div>
            </div>

            <dl class="mt-3 grid grid-cols-1 gap-x-4 gap-y-1.5 text-xs sm:grid-cols-2">
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">{{ t("schedules.metaPlugin") }}</dt>
                <dd class="min-w-0 truncate">
                  {{ task.pluginName }}
                  <span class="font-mono text-[11px] text-muted-foreground"
                    >({{ task.pluginId }})</span
                  >
                </dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">
                  {{ t("schedules.metaCommand") }}
                </dt>
                <dd class="min-w-0 truncate">
                  <template v-if="task.commandName || task.commandId">
                    {{ task.commandName ?? task.commandId }}
                    <span
                      v-if="task.commandName && task.commandId"
                      class="font-mono text-[11px] text-muted-foreground"
                      >({{ task.commandId }})</span
                    >
                  </template>
                  <template v-else>{{ t("schedules.none") }}</template>
                </dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">{{ t("schedules.metaCode") }}</dt>
                <dd class="font-mono text-[11px]">{{ task.code }}</dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">{{ t("schedules.metaRule") }}</dt>
                <dd class="min-w-0 truncate">{{ formatRule(task) }}</dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">
                  {{ t("schedules.metaCreatedAt") }}
                </dt>
                <dd>{{ formatDateTime(task.createdAt) }}</dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">
                  {{ t("schedules.metaNextRun") }}
                </dt>
                <dd class="font-medium">{{ formatDateTime(task.nextRunAt) }}</dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">
                  {{ t("schedules.metaLastRun") }}
                </dt>
                <dd>{{ formatDateTime(task.lastRunAt) }}</dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">{{ t("schedules.metaStats") }}</dt>
                <dd>
                  {{
                    t("schedules.statsSummary", {
                      total: task.runCount,
                      success: task.successCount,
                      missed: task.missedCount,
                    })
                  }}
                </dd>
              </div>
              <div class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">
                  {{ t("schedules.metaTimezone") }}
                </dt>
                <dd class="font-mono text-[11px]">{{ task.timezone }}</dd>
              </div>
              <div v-if="formatWindow(task)" class="flex gap-2">
                <dt class="w-20 shrink-0 text-muted-foreground">{{ t("schedules.metaWindow") }}</dt>
                <dd class="min-w-0 truncate text-[11px]">{{ formatWindow(task) }}</dd>
              </div>
            </dl>

            <div class="mt-2.5 border-t border-border/60 pt-2">
              <div class="flex items-center justify-between gap-2">
                <button
                  type="button"
                  class="inline-flex items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground"
                  @click="expandedRuns[taskKey(task)] = !expandedRuns[taskKey(task)]"
                >
                  <ChevronDownIcon v-if="expandedRuns[taskKey(task)]" class="size-3.5" />
                  <ChevronRightIcon v-else class="size-3.5" />
                  {{ t("schedules.runsTitle", { count: task.runs.length }) }}
                </button>
                <Button
                  v-if="task.runs.length && expandedRuns[taskKey(task)]"
                  size="sm"
                  variant="ghost"
                  class="h-6 px-2 text-[11px]"
                  :disabled="busyKey === taskKey(task)"
                  @click="clearRuns(task)"
                >
                  {{ t("schedules.clearRuns") }}
                </Button>
              </div>

              <div v-if="expandedRuns[taskKey(task)]" class="mt-2 space-y-1">
                <p v-if="!task.runs.length" class="text-xs text-muted-foreground">
                  {{ t("schedules.runsEmpty") }}
                </p>
                <div
                  v-for="run in task.runs"
                  :key="run.id"
                  class="flex flex-wrap items-center justify-between gap-2 rounded border border-border/60 bg-card/70 px-2 py-1 text-[11px]"
                >
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="font-medium" :class="runStatusClass(run.status)">
                      {{ runStatusLabel(run.status) }}
                    </span>
                    <span class="rounded bg-muted px-1.5 py-0.5 text-[10px]">
                      {{
                        run.triggerSource === "manual"
                          ? t("schedules.runSourceManual")
                          : t("schedules.runSourceScheduled")
                      }}
                    </span>
                    <span class="font-mono">{{ formatDateTime(run.triggeredAt) }}</span>
                    <span v-if="run.scheduledFor" class="text-muted-foreground">
                      ({{
                        t("schedules.runScheduledFor", { time: formatDateTime(run.scheduledFor) })
                      }})
                    </span>
                  </div>
                  <div class="flex items-center gap-2 text-muted-foreground">
                    <span>{{ t("schedules.runSessions", { count: run.deliveredSessions }) }}</span>
                    <span class="font-mono">{{
                      t("schedules.runDuration", { ms: run.durationMs })
                    }}</span>
                    <span v-if="run.message" class="max-w-52 truncate">{{ run.message }}</span>
                  </div>
                </div>
              </div>
            </div>
          </article>
        </div>
      </div>
    </SettingsGroup>
  </section>
</template>
