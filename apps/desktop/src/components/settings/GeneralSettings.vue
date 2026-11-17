<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import {
  PhArrowClockwise as RefreshCw,
  PhFolderOpen as FolderOpen,
  PhX as X,
} from "@phosphor-icons/vue";
import type {
  AppIndexSnapshot,
  AutoPasteSeconds,
  ClearSearchIdle,
  FileIndexSnapshot,
  MaintenanceAction,
  ReturnToSearch,
  SolSettings,
} from "@sol/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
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
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host, listenHost } from "@/lib/host";
import { matchesGeneralGroup } from "@/lib/settings-search";
import BackupSettings from "./BackupSettings.vue";
import ClipboardHistoryPreferences from "./ClipboardHistoryPreferences.vue";

const props = defineProps<{ draft: SolSettings; search: string }>();
const emit = defineEmits<{ reset: [] }>();
const { t } = useI18n();

const appsCount = ref(0);
const indexing = ref(false);
const indexError = ref<string | null>(null);
const reindexing = ref(false);
const filesCount = ref(0);
const fileIndexing = ref(false);
const fileError = ref<string | null>(null);
const maintenanceNotice = ref<string | null>(null);
const maintenanceError = ref<string | null>(null);
const maintenanceBusy = ref<MaintenanceAction | null>(null);
const fileRootBusy = ref(false);
const fileRootError = ref<string | null>(null);
let unlisten: UnlistenFn | null = null;
let filesUnlisten: UnlistenFn | null = null;
let indexRevision = -1;

const delayDisabled = computed(() => props.draft.blurPolicy !== "delay");

const AUTO_PASTE_OPTIONS: readonly AutoPasteSeconds[] = [0, 1, 3, 5, 10];
const CLEAR_IDLE_OPTIONS: readonly ClearSearchIdle[] = [
  "onShow",
  "immediate",
  "1m",
  "2m",
  "3m",
  "5m",
  "10m",
  "never",
];
const RETURN_OPTIONS: readonly ReturnToSearch[] = [
  "immediate",
  "30s",
  "1m",
  "3m",
  "5m",
  "10m",
  "never",
];

function autoPasteLabel(value: AutoPasteSeconds): string {
  return value === 0
    ? t("general.autoPaste.off")
    : t("general.autoPaste.seconds", { count: value });
}

function applyIndex(snapshot: AppIndexSnapshot): void {
  if (snapshot.revision < indexRevision) {
    return;
  }
  indexRevision = snapshot.revision;
  appsCount.value = snapshot.count;
  indexing.value = snapshot.indexing;
  indexError.value = snapshot.error;
}

async function loadIndex(): Promise<void> {
  try {
    applyIndex(await host.appsList());
  } catch (cause) {
    indexError.value = asHostError(cause).message;
  }
}

async function reindex(): Promise<void> {
  reindexing.value = true;
  try {
    applyIndex(await host.appsRescan());
  } catch (cause) {
    indexError.value = asHostError(cause).message;
  } finally {
    reindexing.value = false;
  }
}

function applyFiles(snapshot: FileIndexSnapshot): void {
  filesCount.value = snapshot.count;
  fileIndexing.value = snapshot.indexing;
  fileError.value = snapshot.error;
}

async function loadFiles(rescan = false): Promise<void> {
  try {
    applyFiles(rescan ? await host.filesRescan() : await host.filesState());
  } catch (cause) {
    fileError.value = asHostError(cause).message;
  }
}

async function runMaintenance(action: MaintenanceAction): Promise<void> {
  maintenanceBusy.value = action;
  maintenanceNotice.value = null;
  maintenanceError.value = null;
  try {
    const result = await host.maintenanceRun(action);
    maintenanceNotice.value = t("general.maintenanceDone", { message: result.message });
    if (action === "rebuild-files") {
      void loadFiles();
    }
  } catch (cause) {
    maintenanceError.value = t("general.maintenanceFailed", {
      message: asHostError(cause).message,
    });
  } finally {
    maintenanceBusy.value = null;
  }
}

async function addFileRoot(): Promise<void> {
  if (props.draft.fileSearchDirectories.length >= 8) {
    fileRootError.value = t("general.fileSearchRootLimit");
    return;
  }
  fileRootBusy.value = true;
  fileRootError.value = null;
  try {
    const path = await host.pickDirectory(t("general.fileSearchAddDir"));
    if (path && !props.draft.fileSearchDirectories.includes(path)) {
      props.draft.fileSearchDirectories = [...props.draft.fileSearchDirectories, path];
    }
  } catch (cause) {
    fileRootError.value = asHostError(cause).message;
  } finally {
    fileRootBusy.value = false;
  }
}

function removeFileRoot(path: string): void {
  fileRootError.value = null;
  props.draft.fileSearchDirectories = props.draft.fileSearchDirectories.filter(
    (root) => root !== path,
  );
}

function updateNumber(
  field: "blurDelayMs" | "pluginSessionIdleMinutes",
  value: string | number,
): void {
  const parsed =
    typeof value === "number"
      ? value
      : field === "pluginSessionIdleMinutes"
        ? value.trim()
          ? Number(value)
          : Number.NaN
        : Number.parseInt(value, 10);
  if (Number.isFinite(parsed)) {
    props.draft[field] = parsed;
  }
}

function setAutoPaste(value: unknown): void {
  const parsed = Number(value);
  if (AUTO_PASTE_OPTIONS.includes(parsed as AutoPasteSeconds)) {
    props.draft.autoPasteSeconds = parsed as AutoPasteSeconds;
  }
}

function setMaxResults(value: unknown): void {
  const parsed = Number(value);
  if (Number.isInteger(parsed) && parsed >= 1 && parsed <= 100) {
    props.draft.maxResults = parsed;
  }
}

onMounted(async () => {
  unlisten = await listenHost<AppIndexSnapshot>("apps:indexed", applyIndex);
  filesUnlisten = await listenHost("files:indexed", () => void loadFiles());
  await Promise.all([loadIndex(), loadFiles()]);
});

onBeforeUnmount(() => {
  unlisten?.();
  filesUnlisten?.();
});
</script>

<template>
  <section class="space-y-8">
    <div v-show="matchesGeneralGroup('appearance', search)">
      <h2 class="border-b border-border pb-2 text-sm font-semibold">
        {{ t("general.appearance") }}
      </h2>
      <div class="mt-1">
        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.theme") }}</p>
          <Select v-model="draft.theme">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="system">{{ t("general.theme.system") }}</SelectItem>
              <SelectItem value="light">{{ t("general.theme.light") }}</SelectItem>
              <SelectItem value="dark">{{ t("general.theme.dark") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.language") }}</p>
          <Select v-model="draft.language">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="zh-CN">{{ t("general.language.zh-CN") }}</SelectItem>
              <SelectItem value="en-US">{{ t("general.language.en-US") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.animations") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ t("general.animationsHint") }}</p>
          </div>
          <Switch v-model="draft.animationsEnabled" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.displayMode") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.displayModeHint") }}
            </p>
          </div>
          <Select v-model="draft.displayMode">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="list">{{ t("mode.list") }}</SelectItem>
              <SelectItem value="aggregate">{{ t("mode.aggregate") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>
      </div>
    </div>

    <div v-show="matchesGeneralGroup('behavior', search)">
      <h2 class="border-b border-border pb-2 text-sm font-semibold">{{ t("general.behavior") }}</h2>
      <div class="mt-1">
        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.autostart") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ t("general.autostartHint") }}</p>
          </div>
          <Switch v-model="draft.autostart" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.showHotkeyHint") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.showHotkeyHintHint") }}
            </p>
          </div>
          <Switch v-model="draft.showHotkeyHint" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.showResultPath") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.showResultPathHint") }}
            </p>
          </div>
          <Switch v-model="draft.showResultPath" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.showHostCommands") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.showHostCommandsHint") }}
            </p>
          </div>
          <Switch v-model="draft.showHostCommands" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.showRecent") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.showRecentHint") }}
            </p>
          </div>
          <Switch v-model="draft.showRecent" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.maxResults") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ t("general.maxResultsHint") }}</p>
          </div>
          <Input
            type="number"
            min="1"
            max="100"
            class="h-8 w-36"
            :model-value="draft.maxResults"
            @update:model-value="setMaxResults"
          />
        </div>
      </div>
    </div>

    <div v-show="matchesGeneralGroup('search', search)">
      <h2 class="border-b border-border pb-2 text-sm font-semibold">{{ t("general.search") }}</h2>
      <div class="mt-1">
        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.autoPaste") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ t("general.autoPasteHint") }}</p>
          </div>
          <Select :model-value="draft.autoPasteSeconds" @update:model-value="setAutoPaste">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem v-for="option in AUTO_PASTE_OPTIONS" :key="option" :value="option">
                {{ autoPasteLabel(option) }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.clearAfterLaunch") }}</p>
          <Switch v-model="draft.clearQueryAfterLaunch" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.spaceToOpen") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">{{ t("general.spaceToOpenHint") }}</p>
          </div>
          <Switch v-model="draft.spaceToOpen" :aria-label="t('general.spaceToOpen')" />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.clearSearchIdle") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.clearSearchIdleHint") }}
            </p>
          </div>
          <Select v-model="draft.clearSearchIdle">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem v-for="option in CLEAR_IDLE_OPTIONS" :key="option" :value="option">
                {{ t(`general.clearSearchIdle.${option}`) }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.returnToSearch") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.returnToSearchHint") }}
            </p>
          </div>
          <Select v-model="draft.returnToSearch">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem v-for="option in RETURN_OPTIONS" :key="option" :value="option">
                {{ t(`general.returnToSearch.${option}`) }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.returnAfterExecute") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.returnAfterExecuteHint") }}
            </p>
          </div>
          <Switch
            v-model="draft.returnToSearchAfterExecute"
            :aria-label="t('general.returnAfterExecute')"
          />
        </div>
        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.pluginEscape") }}</p>
          <Select v-model="draft.pluginEscapeBehavior"
            ><SelectTrigger class="h-8 w-36" :aria-label="t('general.pluginEscape')"
              ><SelectValue /></SelectTrigger
            ><SelectContent
              ><SelectItem value="returnToSearch">{{
                t("general.pluginEscape.returnToSearch")
              }}</SelectItem
              ><SelectItem value="hide">{{
                t("general.pluginEscape.hide")
              }}</SelectItem></SelectContent
            ></Select
          >
        </div>
        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.placeholder") }}</p>
          <Input
            v-model="draft.placeholder"
            maxlength="80"
            class="h-8 w-72"
            :placeholder="t('search.placeholder')"
          />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.pluginSessionIdle") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.pluginSessionIdleHint") }}
            </p>
          </div>
          <Input
            type="number"
            min="0"
            max="1440"
            step="1"
            class="h-8 w-24 text-right"
            :aria-label="t('general.pluginSessionIdle')"
            :model-value="draft.pluginSessionIdleMinutes"
            @update:model-value="
              (value: string | number) => updateNumber('pluginSessionIdleMinutes', value)
            "
          />
        </div>
      </div>
    </div>

    <ClipboardHistoryPreferences
      v-show="matchesGeneralGroup('clipboardHistory', search)"
      :draft="draft.clipboardHistory"
    />

    <div v-show="matchesGeneralGroup('window', search)">
      <h2 class="border-b border-border pb-2 text-sm font-semibold">{{ t("general.window") }}</h2>
      <div class="mt-1">
        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.alwaysOnTop") }}</p>
          <Switch v-model="draft.alwaysOnTop" :aria-label="t('general.alwaysOnTop')" />
        </div>
        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.blur") }}</p>
          <Select v-model="draft.blurPolicy">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="always">{{ t("general.blur.always") }}</SelectItem>
              <SelectItem value="never">{{ t("general.blur.never") }}</SelectItem>
              <SelectItem value="delay">{{ t("general.blur.delay") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm" :class="delayDisabled ? 'text-muted-foreground' : ''">
            {{ t("general.blurDelay") }}
          </p>
          <Input
            type="number"
            min="100"
            max="2000"
            step="50"
            class="h-8 w-24 text-right"
            :disabled="delayDisabled"
            :model-value="draft.blurDelayMs"
            @update:model-value="(value: string | number) => updateNumber('blurDelayMs', value)"
          />
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.windowPosition") }}</p>
          <Select v-model="draft.windowPosition">
            <SelectTrigger class="h-8 w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="cursor">{{ t("general.position.cursor") }}</SelectItem>
              <SelectItem value="primary">{{ t("general.position.primary") }}</SelectItem>
              <SelectItem value="lastActive">{{ t("general.position.lastActive") }}</SelectItem>
              <SelectItem value="remember">{{ t("general.position.remember") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <p class="text-sm">{{ t("general.logLevel") }}</p>
          <Select v-model="draft.logLevel">
            <SelectTrigger class="h-8 w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value="error">{{ t("general.logLevel.error") }}</SelectItem>
              <SelectItem value="warn">{{ t("general.logLevel.warn") }}</SelectItem>
              <SelectItem value="info">{{ t("general.logLevel.info") }}</SelectItem>
              <SelectItem value="debug">{{ t("general.logLevel.debug") }}</SelectItem>
            </SelectContent>
          </Select>
        </div>
      </div>
    </div>

    <div v-show="matchesGeneralGroup('index', search)">
      <h2 class="border-b border-border pb-2 text-sm font-semibold">{{ t("general.index") }}</h2>
      <div class="mt-1">
        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">
              {{ indexing ? t("general.indexing") : t("general.indexCount", { count: appsCount }) }}
            </p>
            <p v-if="indexError" class="mt-0.5 text-xs text-destructive">
              {{ t("general.indexError", { message: indexError }) }}
            </p>
          </div>
          <Button variant="outline" size="sm" :disabled="reindexing || indexing" @click="reindex">
            <RefreshCw class="size-3.5" :class="reindexing ? 'animate-spin' : ''" />
            {{ t("general.reindex") }}
          </Button>
        </div>

        <div class="flex items-center justify-between gap-4 py-3">
          <div>
            <p class="text-sm">{{ t("general.fileSearch") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.fileSearchHint") }}
            </p>
          </div>
          <Switch v-model="draft.fileSearchEnabled" />
        </div>

        <div class="py-3">
          <template v-if="draft.fileSearchEnabled">
            <div class="flex items-center justify-between gap-3">
              <p class="text-sm">
                {{
                  fileIndexing
                    ? t("general.indexing")
                    : t("general.fileIndexCount", { count: filesCount })
                }}
              </p>
              <Button
                variant="outline"
                size="sm"
                :disabled="fileRootBusy || draft.fileSearchDirectories.length >= 8"
                @click="addFileRoot"
              >
                <FolderOpen class="size-3.5" />
                {{ t("general.fileSearchAddDir") }}
              </Button>
            </div>
            <div v-if="draft.fileSearchDirectories.length" class="mt-2 space-y-1">
              <div
                v-for="root in draft.fileSearchDirectories"
                :key="root"
                class="flex items-center gap-2 py-1.5"
              >
                <span class="min-w-0 flex-1 truncate text-xs" :title="root">{{ root }}</span>
                <button
                  type="button"
                  class="shrink-0 rounded p-0.5 text-muted-foreground hover:bg-hover-background hover:text-foreground focus-visible:bg-muted"
                  :aria-label="t('general.fileSearchRemoveDir')"
                  @click="removeFileRoot(root)"
                >
                  <X class="size-3.5" />
                </button>
              </div>
            </div>
            <p v-else class="mt-1 text-xs text-muted-foreground">
              {{ t("general.fileSearchNoRoots") }}
            </p>
            <p class="mt-1 text-xs text-muted-foreground">
              {{
                t("general.fileSearchDirectoriesHint", {
                  count: draft.fileSearchDirectories.length,
                })
              }}
            </p>
            <p v-if="fileRootError" class="mt-1 text-xs text-destructive">{{ fileRootError }}</p>
            <p v-if="fileError" class="mt-1 text-xs text-muted-foreground">{{ fileError }}</p>
          </template>
          <p v-else class="text-sm text-muted-foreground">{{ t("general.fileSearchDisabled") }}</p>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 py-3">
          <div>
            <p class="text-sm">{{ t("general.maintenance") }}</p>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t("general.clearCacheHint") }}
            </p>
            <p v-if="maintenanceNotice" class="mt-1 text-xs text-muted-foreground">
              {{ maintenanceNotice }}
            </p>
            <p v-if="maintenanceError" class="mt-1 text-xs text-destructive">
              {{ maintenanceError }}
            </p>
          </div>
          <div class="flex flex-wrap gap-2">
            <Button
              variant="outline"
              size="sm"
              :disabled="fileIndexing || maintenanceBusy !== null"
              @click="runMaintenance('rebuild-files')"
            >
              <RefreshCw class="size-3.5" :class="fileIndexing ? 'animate-spin' : ''" />
              {{ t("command.rescanFiles") }}
            </Button>
            <Button
              variant="outline"
              size="sm"
              :disabled="maintenanceBusy !== null"
              @click="runMaintenance('clear-cache')"
            >
              {{ t("general.clearCache") }}
            </Button>
          </div>
        </div>
      </div>
    </div>

    <BackupSettings v-show="matchesGeneralGroup('backup', search)" />

    <div v-show="matchesGeneralGroup('reset', search)" class="flex justify-end">
      <AlertDialog>
        <AlertDialogTrigger as-child>
          <Button variant="ghost" size="sm">{{ t("settings.resetGeneral") }}</Button>
        </AlertDialogTrigger>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{{ t("settings.resetTitle") }}</AlertDialogTitle>
            <AlertDialogDescription>{{ t("settings.resetDescription") }}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{{ t("settings.cancel") }}</AlertDialogCancel>
            <AlertDialogAction @click="emit('reset')">
              {{ t("settings.confirmReset") }}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  </section>
</template>
