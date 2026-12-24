<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch, type Component } from "vue";
import {
  PhArrowClockwise,
  PhClipboardText,
  PhDatabase,
  PhDevices,
  PhDownloadSimple,
  PhFile,
  PhGearSix,
  PhInfo,
  PhPuzzlePiece,
  PhSignOut,
  PhSlidersHorizontal,
  PhTrash,
} from "@phosphor-icons/vue";
import { Button, Switch, Tooltip, TooltipContent, TooltipTrigger } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { showToast } from "@/composables/use-toast";
import { asHostError, host } from "@/lib/host";
import {
  workspaceStateKey,
  workspaceStateColor,
  type WorkspaceArea,
  type WorkspaceChange,
  type WorkspaceDecision,
  type WorkspaceDevice,
  type WorkspaceIssue,
  type WorkspaceOverview,
  type WorkspaceStatus,
} from "@/lib/workspace";
import type { PluginInstallDraft } from "@sol/core";
import SettingsGroup from "./SettingsGroup.vue";
import SettingsRow from "./SettingsRow.vue";

const emit = defineEmits<{
  login: [event: MouseEvent];
  managePlugins: [];
  prepared: [draft: PluginInstallDraft];
}>();
defineProps<{ loadError?: string; lastAccount?: string }>();
const status = defineModel<WorkspaceStatus>("status");
const { t, language } = useI18n();
const areas = {
  preferences: PhGearSix,
  installations: PhPuzzlePiece,
  options: PhSlidersHorizontal,
  entries: PhDatabase,
  clipboard: PhClipboardText,
} satisfies Record<WorkspaceArea, Component>;
const preferenceLabelKeys: Record<string, string> = {
  theme: "general.theme",
  language: "general.language",
  displayMode: "general.displayMode",
  blurPolicy: "general.blur",
  blurDelayMs: "general.blurDelay",
  autoPasteSeconds: "general.autoPaste",
  clearQueryAfterLaunch: "general.clearAfterLaunch",
  spaceToOpen: "general.spaceToOpen",
  clearSearchIdle: "general.clearSearchIdle",
  returnToSearch: "general.returnToSearch",
  pluginReturnSeconds: "general.pluginReturnSeconds",
  pluginSessionIdleMinutes: "general.pluginSessionIdle",
  pluginPreferences: "plugins.behavior.title",
  commandPreferences: "workspace.pref.commandPreferences",
  clipboardHistory: "general.clipboardHistory",
  showHotkeyHint: "general.showHotkeyHint",
  showResultPath: "general.showResultPath",
  showHostCommands: "general.showHostCommands",
  showRecent: "general.showRecent",
  logLevel: "general.logLevel",
  maxResults: "general.maxResults",
  animationsEnabled: "general.animations",
  placeholder: "general.placeholder",
  windowPosition: "general.windowPosition",
  windowTop: "general.windowTop",
  alwaysOnTop: "general.alwaysOnTop",
};
function formatIssueKey(issue: WorkspaceIssue): string {
  if (issue.area === "preferences" && issue.key.length === 1) {
    const labelKey = preferenceLabelKeys[issue.key[0]!];
    if (labelKey) return t(labelKey);
  }
  return issue.key.join(" / ");
}
const working = ref(false);
type Toggle = WorkspaceArea | "auto" | "clipboardFiles";
const edits = ref<Partial<Record<Toggle, { value: boolean }>>>({});
let saves = Promise.resolve();
const busy = computed(
  () => working.value || status.value?.running || Object.keys(edits.value).length > 0,
);
watch(
  () => status.value?.account?.id,
  () => {
    edits.value = {};
  },
  { flush: "sync" },
);
function selected(key: Toggle): boolean {
  const saved = status.value;
  return (
    edits.value[key]?.value ??
    !!(key === "auto"
      ? saved?.enabled && saved.auto
      : key === "clipboardFiles"
        ? saved?.clipboardFiles
        : saved?.scopes.includes(key))
  );
}
const identity = computed(() => status.value?.account?.email || status.value?.account?.id || "");
const stateLabel = computed(() => (status.value ? t(workspaceStateKey(status.value)) : ""));
const lastSync = computed(() =>
  status.value?.lastSyncAt
    ? t("workspace.lastSync", {
        date: new Date(status.value.lastSyncAt).toLocaleString(language.value),
      })
    : t("workspace.notRun"),
);
let mounted = true;
const scopeHelpOpen = ref(false);
const detailsOpen = ref(false);
const OVERVIEW_CACHE_PREFIX = "sol.workspace.overview.v3";
function overviewCacheKey(accountId: string, section: keyof WorkspaceOverview): string {
  return `${OVERVIEW_CACHE_PREFIX}.${section}:${accountId}`;
}
function readCachedOverview<K extends keyof WorkspaceOverview>(
  accountId: string,
  section: K,
): WorkspaceOverview[K] | undefined {
  const key = overviewCacheKey(accountId, section);
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as WorkspaceOverview[K]) : undefined;
  } catch {
    try {
      localStorage.removeItem(key);
    } catch {
      // Ignore storage errors.
    }
    return undefined;
  }
}
function writeCachedOverview<K extends keyof WorkspaceOverview>(
  accountId: string,
  section: K,
  value: WorkspaceOverview[K],
): void {
  try {
    localStorage.setItem(overviewCacheKey(accountId, section), JSON.stringify(value));
  } catch {
    // Ignore storage quota or private-mode errors; the live request still succeeds.
  }
}
function clearCachedOverview(accountId: string): void {
  try {
    localStorage.removeItem(overviewCacheKey(accountId, "usage"));
    localStorage.removeItem(overviewCacheKey(accountId, "devices"));
  } catch {
    // Ignore storage errors.
  }
}
function useOverviewSection<K extends keyof WorkspaceOverview>(section: K) {
  const data = shallowRef<WorkspaceOverview[K]>();
  const loading = ref(false);
  const failed = ref(false);
  let sequence = 0;
  async function refresh(notify = false) {
    const request = ++sequence;
    const account = status.value?.account?.id;
    const current = () => mounted && request === sequence && account === status.value?.account?.id;
    failed.value = false;
    loading.value = !!account;
    if (!account) return;
    try {
      const result = await host.workspaceOverview(account, section);
      if (current()) {
        data.value = result[section];
        writeCachedOverview(account, section, result[section]);
      }
    } catch {
      if (current()) {
        failed.value = true;
        if (notify)
          showToast(t(data.value ? "workspace.overviewStale" : "workspace.overviewError"), "error");
      }
    } finally {
      if (current()) loading.value = false;
    }
  }
  watch(
    [() => status.value?.account?.id, () => status.value?.lastSyncAt],
    ([account], [previous]) => {
      if (account !== previous) {
        data.value = account ? readCachedOverview(account, section) : undefined;
      }
      void refresh();
    },
    { immediate: true },
  );
  return { data, loading, failed, refresh };
}
const {
  data: usage,
  loading: loadingUsage,
  failed: usageFailed,
  refresh: refreshUsage,
} = useOverviewSection("usage");
const {
  data: devices,
  loading: loadingDevices,
  failed: devicesFailed,
  refresh: refreshDevices,
} = useOverviewSection("devices");
const usedBytes = computed(
  () =>
    usage.value &&
    usage.value.payloadBytes +
      usage.value.imageBytes +
      usage.value.fileBytes +
      usage.value.packageBytes,
);
const number = computed(() => new Intl.NumberFormat(language.value, { maximumFractionDigits: 1 }));
function bytes(value?: number | null): string {
  if (value == null) return "—";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${number.value.format(value)} ${units[unit]}`;
}

async function perform(action: () => Promise<void>): Promise<void> {
  if (busy.value) return;
  working.value = true;
  try {
    await action();
  } catch (reason) {
    showToast(asHostError(reason).message, "error");
  } finally {
    working.value = false;
  }
}

async function retryStatus(): Promise<void> {
  await perform(async () => {
    status.value = await host.workspaceStatus();
  });
}

async function signOut(): Promise<void> {
  const accountId = status.value?.account?.id;
  await perform(async () => {
    await host.workspaceSignOut();
    if (accountId) clearCachedOverview(accountId);
    status.value = await host.workspaceStatus();
    showToast(t("workspace.signedOut"));
  });
}

function update(key: Toggle, value: boolean): void {
  const account = status.value?.account?.id;
  if (!account) return;
  const pending = edits.value;
  pending[key] = { value };
  const edit = pending[key];
  saves = saves.then(async () => {
    if (pending !== edits.value || pending[key] !== edit) return;
    const change: WorkspaceChange =
      key === "auto"
        ? { enabled: true, auto: value }
        : key === "clipboardFiles"
          ? { clipboardFiles: value }
          : { scope: { area: key, enabled: value } };
    try {
      const next = await host.workspaceUpdate(account, change);
      if (mounted && pending === edits.value) status.value = next;
    } catch (cause) {
      if (mounted && pending === edits.value && pending[key] === edit)
        showToast(asHostError(cause).message, "error");
    } finally {
      if (pending[key] === edit) delete pending[key];
    }
  });
}

async function run(issue?: WorkspaceIssue, choice?: WorkspaceDecision["choice"]): Promise<void> {
  await perform(async () => {
    const decision =
      issue && choice
        ? {
            scope: issue.scope,
            area: issue.area,
            key: issue.key,
            revision: issue.revision,
            deviceStamp: issue.deviceStamp,
            choice,
          }
        : undefined;
    status.value = await host.workspaceRun(decision);
    if (status.value.error) {
      showToast(status.value.error.message || t("workspace.syncError"), "error");
      return;
    }
    const unfinished = status.value.pending || status.value.issueCount > 0;
    showToast(
      t(unfinished ? "workspace.needsAttention" : "workspace.syncDone"),
      unfinished ? "info" : "success",
    );
  });
}

async function restorePlugin(issue: WorkspaceIssue): Promise<void> {
  await perform(async () => {
    const draft = await host.workspacePreparePlugin(issue.key[0]!, issue.revision);
    if (mounted) emit("prepared", draft);
    else await host.pluginsDiscard(draft.token);
  });
}

async function adoptDevice(device: WorkspaceDevice): Promise<void> {
  await perform(async () => {
    const res = await host.workspaceAdoptDevice(device.id, false);
    status.value = await host.workspaceStatus();
    void refreshUsage();
    void refreshDevices();
    showToast(
      res.copiedCount > 0
        ? t("workspace.adoptDone", { count: number.value.format(res.copiedCount) })
        : t("workspace.adoptEmpty"),
      res.copiedCount > 0 ? "success" : "info",
    );
  });
}

async function removeDevice(device: WorkspaceDevice): Promise<void> {
  await perform(async () => {
    await host.workspaceRemoveDevice(device.id);
    await refreshDevices();
    void refreshUsage();
    showToast(t("workspace.removeDeviceDone"), "success");
  });
}

onBeforeUnmount(() => {
  mounted = false;
});
</script>

<template>
  <section class="@container flex min-w-0 flex-col gap-3.5 text-xs" :aria-label="t('nav.sync')">
    <Button
      v-if="!status && loadError"
      size="sm"
      variant="ghost"
      class="self-start"
      :title="loadError"
      :disabled="busy"
      @click="retryStatus"
    >
      <PhArrowClockwise class="size-4" aria-hidden="true" />{{ t("workspace.retryStatus") }}
    </Button>
    <p v-else-if="!status" role="status" class="text-muted-foreground">
      {{ t("workspace.loading") }}
    </p>
    <div
      v-else-if="!status.configured || !status.account"
      class="flex flex-col items-center gap-2.5 px-6 py-11 text-center"
    >
      <img
        :src="'/app-icon.png'"
        alt=""
        draggable="false"
        class="size-[52px] rounded-xl dark:invert"
      />
      <h2 class="text-base font-semibold">
        {{
          t(
            !status.configured
              ? "nav.sync"
              : lastAccount
                ? "workspace.signedOut"
                : "workspace.signInTitle",
          )
        }}
      </h2>
      <p class="mt-0.5 text-muted-foreground">
        {{
          t(
            !status.configured
              ? "workspace.unconfigured"
              : lastAccount
                ? "workspace.signedOutNote"
                : "workspace.authNote",
          )
        }}
      </p>
      <template v-if="status.configured">
        <p v-if="lastAccount" class="max-w-full text-xs break-all text-muted-foreground">
          {{ t("workspace.lastAccount", { email: lastAccount }) }}
        </p>
        <Button
          type="button"
          aria-haspopup="dialog"
          class="mt-1.5 h-9 w-full max-w-[220px]"
          @click="emit('login', $event)"
        >
          {{ t(lastAccount ? "workspace.signInAgain" : "workspace.signIn") }}
        </Button>
      </template>
    </div>
    <template v-else>
      <SettingsGroup :title="t('workspace.account')" :aria-label="t('workspace.account')">
        <SettingsRow class="flex-wrap">
          <template #label>
            <div class="flex min-w-0 items-center gap-3">
              <span
                aria-hidden="true"
                class="grid size-9 shrink-0 place-items-center rounded-full border border-border bg-background text-sm font-semibold"
                >{{ identity.slice(0, 1).toUpperCase() }}</span
              >
              <div class="min-w-0">
                <h3
                  id="workspace-identity"
                  tabindex="-1"
                  class="truncate text-sm font-medium outline-none"
                  :title="identity"
                >
                  {{ identity }}
                </h3>
                <p
                  role="status"
                  :title="
                    status.error?.message || (status.pending ? t('workspace.pending') : undefined)
                  "
                  class="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-xs text-muted-foreground"
                >
                  <span
                    aria-hidden="true"
                    class="size-1.5 rounded-full bg-current"
                    :class="workspaceStateColor(status)"
                  />
                  <span class="whitespace-nowrap">{{ stateLabel }}</span>
                  <span class="whitespace-nowrap">{{ lastSync }}</span>
                </p>
              </div>
            </div>
          </template>
          <Button
            variant="outline"
            size="sm"
            :disabled="busy || !status.scopes.length"
            @click="run()"
          >
            <PhArrowClockwise class="size-4" aria-hidden="true" />{{ t("workspace.run") }}
          </Button>
          <Button variant="outline" size="sm" :disabled="busy" @click="signOut">
            <PhSignOut class="size-4" aria-hidden="true" />{{ t("workspace.signOut") }}
          </Button>
        </SettingsRow>
      </SettingsGroup>

      <SettingsGroup :title="t('workspace.sync')" :aria-label="t('workspace.sync')">
        <template #actions>
          <Tooltip v-model:open="scopeHelpOpen" :delay-duration="150" disable-closing-trigger>
            <TooltipTrigger as-child>
              <Button
                variant="ghost"
                size="icon-xs"
                class="mt-0.5 text-muted-foreground"
                :aria-label="t('workspace.scopeHelp')"
                @click="scopeHelpOpen = true"
              >
                <PhInfo class="size-4" aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent
              side="bottom"
              align="start"
              :collision-padding="12"
              class="grid w-64 gap-2 p-3 leading-relaxed"
            >
              <p>{{ t("workspace.scopeTiming") }}</p>
              <p>{{ t("workspace.note.clipboard") }}</p>
            </TooltipContent>
          </Tooltip>
        </template>
        <SettingsRow :label="t('workspace.autoSync')">
          <Switch
            id="workspace-auto"
            :aria-label="t('workspace.autoSync')"
            :model-value="selected('auto')"
            :aria-busy="edits.auto !== undefined"
            @update:model-value="(auto) => update('auto', auto)"
          />
        </SettingsRow>
        <section
          class="sol-settings-row flex flex-wrap items-center gap-x-3 gap-y-2"
          aria-labelledby="workspace-quota"
        >
          <div class="flex items-center gap-1">
            <h3 id="workspace-quota" class="text-sm">{{ t("workspace.quota") }}</h3>
            <Tooltip v-model:open="detailsOpen" :delay-duration="150" disable-closing-trigger>
              <TooltipTrigger as-child>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  class="text-muted-foreground"
                  :aria-label="t('workspace.usageDetails')"
                  @click="detailsOpen = true"
                >
                  <PhInfo class="size-4" aria-hidden="true" />
                </Button>
              </TooltipTrigger>
              <TooltipContent
                side="bottom"
                align="start"
                :collision-padding="12"
                class="grid w-64 gap-2.5 p-3"
              >
                <dl class="workspace-metrics">
                  <dt>{{ t("workspace.payload") }}</dt>
                  <dd>{{ bytes(usage?.payloadBytes) }}</dd>
                  <dt>{{ t("workspace.images") }}</dt>
                  <dd>{{ bytes(usage?.imageBytes) }}</dd>
                  <dt>{{ t("workspace.files") }}</dt>
                  <dd>{{ bytes(usage?.fileBytes) }}</dd>
                  <dt>{{ t("workspace.area.installations") }}</dt>
                  <dd>{{ bytes(usage?.packageBytes) }}</dd>
                  <dt>{{ t("workspace.deviceRecords") }}</dt>
                  <dd>
                    {{
                      usage
                        ? t("workspace.itemCount", {
                            count: number.format(usage.deviceRecordCount),
                          })
                        : "—"
                    }}
                  </dd>
                  <dt>{{ t("workspace.area.clipboard") }}</dt>
                  <dd>
                    {{
                      usage
                        ? t("workspace.itemCount", { count: number.format(usage.clipboardItems) })
                        : "—"
                    }}
                  </dd>
                </dl>
                <div class="grid gap-2 border-t border-current/20 pt-2">
                  <h4 class="font-medium">{{ t("workspace.fileLimits") }}</h4>
                  <dl class="workspace-metrics">
                    <dt>{{ t("workspace.attachments") }}</dt>
                    <dd>{{ bytes(usage?.imageLimit) }}</dd>
                    <dt>{{ t("workspace.area.installations") }}</dt>
                    <dd>{{ bytes(usage?.packageLimit) }}</dd>
                  </dl>
                  <p class="text-xs leading-relaxed opacity-85">
                    {{ t("workspace.limitsNote") }}
                  </p>
                </div>
              </TooltipContent>
            </Tooltip>
          </div>
          <div class="ms-auto flex flex-wrap items-center justify-end gap-x-2 gap-y-1 text-xs">
            <span class="quota-used whitespace-nowrap tabular-nums text-muted-foreground"
              >{{ bytes(usedBytes) }} / {{ bytes(usage?.attachmentQuota) }}</span
            >
            <div class="w-24 shrink-0">
              <progress
                v-if="usage"
                id="workspace-attachment-usage"
                class="workspace-progress"
                :aria-label="t('workspace.used')"
                :max="usage.attachmentQuota"
                :value="usedBytes"
              />
              <div v-else class="h-1.5 rounded-full bg-muted" />
            </div>
            <Button
              variant="ghost"
              size="icon-xs"
              :aria-label="t('workspace.refreshUsage')"
              :title="
                usageFailed
                  ? t(usage ? 'workspace.overviewStale' : 'workspace.overviewError')
                  : t('workspace.refreshUsage')
              "
              :class="{ 'text-amber-700 dark:text-amber-400': usageFailed }"
              :disabled="loadingUsage"
              @click="refreshUsage(true)"
            >
              <PhArrowClockwise
                class="size-4"
                :class="{ 'motion-safe:animate-spin': loadingUsage }"
                aria-hidden="true"
              />
            </Button>
          </div>
        </section>
        <div class="@container/scope sol-settings-block">
          <ul
            :aria-label="t('workspace.scopeTitle')"
            class="grid gap-2 @min-[290px]/scope:grid-cols-2"
          >
            <li
              v-for="(icon, area) in areas"
              :key="area"
              class="grid min-w-0 grid-cols-[auto_1fr_auto] items-center gap-x-2 rounded-md border border-border bg-background px-2.5 py-2"
              :title="t(`workspace.note.${area}`)"
            >
              <component :is="icon" class="size-4 text-muted-foreground" aria-hidden="true" />
              <label :for="`workspace-${area}`" class="min-w-0 truncate text-xs">{{
                t(`workspace.area.${area}`)
              }}</label>
              <Switch
                :id="`workspace-${area}`"
                :aria-describedby="`workspace-${area}-note`"
                :model-value="selected(area)"
                :aria-busy="edits[area] !== undefined"
                @update:model-value="(enabled) => update(area, enabled)"
              />
              <span :id="`workspace-${area}-note`" class="sr-only">
                {{ t(`workspace.note.${area}`) }}
              </span>
            </li>
            <li
              class="grid min-w-0 grid-cols-[auto_1fr_auto] items-center gap-x-2 rounded-md border border-border bg-background px-2.5 py-2"
              :class="{ 'opacity-55': !selected('clipboard') }"
              :title="t('workspace.note.clipboard')"
            >
              <PhFile class="size-4 text-muted-foreground" aria-hidden="true" />
              <label for="workspace-clipboard-files" class="min-w-0 truncate text-xs">{{
                t("workspace.files")
              }}</label>
              <Switch
                id="workspace-clipboard-files"
                aria-describedby="workspace-clipboard-note"
                :model-value="selected('clipboardFiles') && selected('clipboard')"
                :disabled="!selected('clipboard')"
                :aria-busy="edits.clipboardFiles !== undefined"
                @update:model-value="(files) => update('clipboardFiles', files)"
              />
            </li>
          </ul>
        </div>
      </SettingsGroup>

      <SettingsGroup
        v-if="status.issueCount || status.pendingAreas.length"
        :title="
          t('workspace.issues', {
            count: status.issueCount + status.pendingAreas.length,
          })
        "
        :aria-label="
          t('workspace.issues', {
            count: status.issueCount + status.pendingAreas.length,
          })
        "
      >
        <article
          v-for="issue in status.issues"
          :key="JSON.stringify([issue.scope, issue.area, issue.key])"
          class="sol-settings-block grid gap-3"
        >
          <h4 class="flex flex-wrap items-baseline gap-x-2 font-medium break-all">
            <span>{{ t(`workspace.area.${issue.area}`) }}</span>
            <span class="text-muted-foreground">{{ formatIssueKey(issue) }}</span>
          </h4>
          <div
            v-if="issue.kind === 'conflict' || issue.deviceSummary || issue.cloudSummary"
            class="grid gap-2.5 @md:grid-cols-2"
          >
            <div
              v-for="side in ['device', 'cloud'] as const"
              :key="side"
              class="grid min-w-0 content-start gap-1.5"
            >
              <span class="text-xs text-muted-foreground">{{ t(`workspace.${side}`) }}</span>
              <pre
                class="max-h-28 overflow-auto rounded-md border border-border bg-background p-2 text-xs break-all whitespace-pre-wrap text-muted-foreground"
                >{{ (side === "device" ? issue.deviceSummary : issue.cloudSummary) || "—" }}</pre>
              <Button
                v-if="issue.kind === 'conflict'"
                variant="outline"
                size="xs"
                class="justify-self-start"
                :disabled="busy"
                @click="run(issue, side)"
                >{{ t(side === "device" ? "workspace.keepDevice" : "workspace.useCloud") }}</Button
              >
            </div>
          </div>
          <template v-if="issue.kind !== 'conflict'">
            <p class="text-xs text-muted-foreground">
              {{ t(`workspace.issue.${issue.kind}`) }}
            </p>
            <Button
              v-if="issue.kind === 'review_plugin'"
              variant="outline"
              size="sm"
              class="h-auto min-h-8 max-w-full justify-self-start whitespace-normal"
              :disabled="busy"
              @click="issue.hasPackage ? restorePlugin(issue) : emit('managePlugins')"
              >{{
                t(issue.hasPackage ? "workspace.restorePackage" : "workspace.managePlugins")
              }}</Button
            >
          </template>
        </article>
        <article
          v-for="area in status.pendingAreas"
          :key="`pending-${area}`"
          class="sol-settings-block grid gap-2"
        >
          <h4 class="flex items-center gap-2 font-medium">
            <component :is="areas[area]" class="size-4 text-muted-foreground" aria-hidden="true" />
            {{ t(`workspace.area.${area}`) }}
          </h4>
          <Button
            variant="outline"
            size="sm"
            class="justify-self-start"
            :disabled="busy"
            @click="run()"
            >{{ t("workspace.run") }}</Button
          >
        </article>
      </SettingsGroup>

      <SettingsGroup :title="t('workspace.devices')" :aria-label="t('workspace.devices')">
        <template #actions>
          <Button
            variant="ghost"
            size="icon-xs"
            class="mt-0.5"
            :aria-label="t('workspace.refreshDevices')"
            :title="
              devicesFailed
                ? t(devices ? 'workspace.overviewStale' : 'workspace.overviewError')
                : t('workspace.refreshDevices')
            "
            :class="{ 'text-amber-700 dark:text-amber-400': devicesFailed }"
            :disabled="loadingDevices"
            @click="refreshDevices(true)"
          >
            <PhArrowClockwise
              class="size-4"
              :class="{ 'motion-safe:animate-spin': loadingDevices }"
              aria-hidden="true"
            />
          </Button>
        </template>
        <template v-if="!devices && loadingDevices">
          <p role="status" class="sr-only">
            {{ t("workspace.overviewLoading") }}
          </p>
          <div aria-hidden="true" class="sol-settings-row flex items-center gap-3">
            <span class="size-8 shrink-0 animate-pulse rounded-md bg-muted" />
            <div class="grid flex-1 gap-1.5">
              <span class="h-3.5 w-36 animate-pulse rounded bg-muted" />
              <span class="h-3 w-48 animate-pulse rounded bg-muted" />
            </div>
          </div>
        </template>
        <ul v-else-if="devices?.length" class="settings-rows">
          <li
            v-for="device in devices"
            :key="device.id"
            class="sol-settings-row flex flex-wrap items-center gap-3"
          >
            <span
              class="grid size-8 shrink-0 place-items-center rounded-md border border-border text-muted-foreground"
              ><PhDevices class="size-4" aria-hidden="true"
            /></span>
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2">
                <span class="truncate text-sm" :title="device.name">{{ device.name }}</span
                ><span
                  v-if="device.current"
                  class="shrink-0 rounded-full border border-border px-1.5 text-xs text-muted-foreground"
                  >{{ t("workspace.currentDevice") }}</span
                >
              </div>
              <p
                class="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs wrap-anywhere text-muted-foreground"
              >
                <span>{{ device.platform }}</span>
                <span>Sol {{ device.version }}</span>
                <time :datetime="new Date(device.lastSeenAt).toISOString()">{{
                  t("workspace.lastSeen", {
                    date: new Date(device.lastSeenAt).toLocaleString(language, {
                      dateStyle: "short",
                      timeStyle: "short",
                    }),
                  })
                }}</time>
              </p>
            </div>
            <div v-if="!device.current" class="flex shrink-0 items-center gap-1.5">
              <Button variant="outline" size="xs" :disabled="busy" @click="adoptDevice(device)">
                <PhDownloadSimple class="size-3.5" aria-hidden="true" />{{
                  t("workspace.adoptDevice")
                }}
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                class="text-muted-foreground hover:text-destructive"
                :aria-label="t('workspace.removeDevice')"
                :title="t('workspace.removeDevice')"
                :disabled="busy"
                @click="removeDevice(device)"
              >
                <PhTrash class="size-3.5" aria-hidden="true" />
              </Button>
            </div>
          </li>
        </ul>
        <p v-else-if="devices && !devicesFailed" class="sol-settings-row text-muted-foreground">
          {{ t("workspace.noDevices") }}
        </p>
      </SettingsGroup>
    </template>
  </section>
</template>

<style scoped>
.settings-rows > li + li {
  position: relative;
}
.settings-rows > li + li::before {
  position: absolute;
  top: 0;
  right: 12px;
  left: 12px;
  height: 1px;
  background: var(--border);
  content: "";
}
.workspace-progress {
  display: block;
  width: 100%;
  height: 6px;
  overflow: hidden;
  appearance: none;
  border: 0;
  border-radius: 999px;
  background: var(--muted);
}
.workspace-progress::-webkit-progress-bar {
  background: var(--muted);
}
.workspace-progress::-webkit-progress-value {
  border-radius: 999px;
  background: var(--primary);
}
.workspace-progress::-moz-progress-bar {
  border-radius: 999px;
  background: var(--primary);
}
.workspace-metrics {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: 4px 12px;
  font-size: 12px;
}
.workspace-metrics dt {
  opacity: 0.78;
}
.workspace-metrics dd {
  text-align: right;
  font-variant-numeric: tabular-nums;
}
</style>
