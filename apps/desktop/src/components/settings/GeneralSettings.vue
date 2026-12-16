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
import { AUTO_PASTE_OPTIONS, CLEAR_SEARCH_IDLE_OPTIONS } from "@/lib/settings-time";
import BackupSettings from "./BackupSettings.vue";
import ClipboardHistoryPreferences from "./ClipboardHistoryPreferences.vue";
import SettingsGroup from "./SettingsGroup.vue";
import SettingsRow from "./SettingsRow.vue";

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
let disposed = false;
let indexRevision = -1;

const delayDisabled = computed(() => props.draft.blurPolicy !== "delay");

const CLEAR_IDLE_OPTIONS = CLEAR_SEARCH_IDLE_OPTIONS;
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

const NUMBER_BOUNDS: Record<
  "blurDelayMs" | "pluginSessionIdleMinutes" | "pluginReturnSeconds" | "windowTop",
  [min: number, max: number]
> = {
  blurDelayMs: [100, 2000],
  pluginSessionIdleMinutes: [0, 1440],
  pluginReturnSeconds: [-1, 86400],
  windowTop: [0, 2000],
};

function updateNumber(field: keyof typeof NUMBER_BOUNDS, value: string | number): void {
  const text = typeof value === "number" ? String(value) : value.trim();
  if (!text) return;
  const parsed = Number(text);
  const [min, max] = NUMBER_BOUNDS[field];
  if (Number.isInteger(parsed) && parsed >= min && parsed <= max) {
    props.draft[field] = parsed;
  }
}

function commitNumberInput(field: keyof typeof NUMBER_BOUNDS | "maxResults", event: Event): void {
  const input = event.target as HTMLInputElement | null;
  if (!input) return;
  const [min, max] = field === "maxResults" ? [1, 100] : NUMBER_BOUNDS[field];
  const text = input.value.trim();
  if (text) {
    const parsed = Math.trunc(Number(text));
    if (Number.isFinite(parsed)) {
      props.draft[field] = Math.min(max, Math.max(min, parsed));
    }
  }
  input.value = String(props.draft[field]);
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
  const stopApps = await listenHost<AppIndexSnapshot>("apps:indexed", applyIndex);
  if (disposed) {
    stopApps();
    return;
  }
  unlisten = stopApps;
  const stopFiles = await listenHost("files:indexed", () => void loadFiles());
  if (disposed) {
    stopFiles();
    return;
  }
  filesUnlisten = stopFiles;
  await Promise.all([loadIndex(), loadFiles()]);
});

onBeforeUnmount(() => {
  disposed = true;
  unlisten?.();
  unlisten = null;
  filesUnlisten?.();
  filesUnlisten = null;
});
</script>

<template>
  <section class="flex flex-col gap-5">
    <SettingsGroup
      v-show="matchesGeneralGroup('appearance', search)"
      :title="t('general.appearance')"
    >
      <SettingsRow :label="t('general.theme')">
        <Select v-model="draft.theme">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.theme.${draft.theme}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="system">{{ t("general.theme.system") }}</SelectItem>
            <SelectItem value="light">{{ t("general.theme.light") }}</SelectItem>
            <SelectItem value="dark">{{ t("general.theme.dark") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow :label="t('general.language')">
        <Select v-model="draft.language">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.language.${draft.language}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="zh-CN">{{ t("general.language.zh-CN") }}</SelectItem>
            <SelectItem value="en-US">{{ t("general.language.en-US") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow :label="t('general.animations')">
        <Switch v-model="draft.animationsEnabled" />
      </SettingsRow>

      <SettingsRow :label="t('general.displayMode')" :hint="t('general.displayModeHint')">
        <Select v-model="draft.displayMode">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`mode.${draft.displayMode}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="list">{{ t("mode.list") }}</SelectItem>
            <SelectItem value="aggregate">{{ t("mode.aggregate") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>
    </SettingsGroup>

    <SettingsGroup v-show="matchesGeneralGroup('behavior', search)" :title="t('general.behavior')">
      <SettingsRow :label="t('general.autostart')">
        <Switch v-model="draft.autostart" />
      </SettingsRow>

      <SettingsRow :label="t('general.showHotkeyHint')">
        <Switch v-model="draft.showHotkeyHint" />
      </SettingsRow>

      <SettingsRow :label="t('general.showResultPath')">
        <Switch v-model="draft.showResultPath" />
      </SettingsRow>

      <SettingsRow :label="t('general.showHostCommands')">
        <Switch v-model="draft.showHostCommands" />
      </SettingsRow>

      <SettingsRow :label="t('general.showRecent')" :hint="t('general.showRecentHint')">
        <Switch v-model="draft.showRecent" />
      </SettingsRow>

      <SettingsRow :label="t('general.maxResults')">
        <Input
          type="number"
          min="1"
          max="100"
          class="h-8 w-24 text-right tabular-nums"
          :aria-label="t('general.maxResults')"
          :model-value="draft.maxResults"
          @update:model-value="setMaxResults"
          @blur="commitNumberInput('maxResults', $event)"
          @change="commitNumberInput('maxResults', $event)"
        />
      </SettingsRow>
    </SettingsGroup>

    <SettingsGroup v-show="matchesGeneralGroup('search', search)" :title="t('general.search')">
      <SettingsRow :label="t('general.autoPaste')" :hint="t('general.autoPasteHint')">
        <Select :model-value="draft.autoPasteSeconds" @update:model-value="setAutoPaste">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ autoPasteLabel(draft.autoPasteSeconds) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem v-for="option in AUTO_PASTE_OPTIONS" :key="option" :value="option">
              {{ autoPasteLabel(option) }}
            </SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow :label="t('general.clearAfterLaunch')">
        <Switch v-model="draft.clearQueryAfterLaunch" />
      </SettingsRow>

      <SettingsRow :label="t('general.spaceToOpen')" :hint="t('general.spaceToOpenHint')">
        <Switch v-model="draft.spaceToOpen" :aria-label="t('general.spaceToOpen')" />
      </SettingsRow>

      <SettingsRow :label="t('general.clearSearchIdle')" :hint="t('general.clearSearchIdleHint')">
        <Select v-model="draft.clearSearchIdle">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.clearSearchIdle.${draft.clearSearchIdle}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem v-for="option in CLEAR_IDLE_OPTIONS" :key="option" :value="option">
              {{ t(`general.clearSearchIdle.${option}`) }}
            </SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow :label="t('general.returnToSearch')" :hint="t('general.returnToSearchHint')">
        <Select v-model="draft.returnToSearch">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.returnToSearch.${draft.returnToSearch}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem v-for="option in RETURN_OPTIONS" :key="option" :value="option">
              {{ t(`general.returnToSearch.${option}`) }}
            </SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow
        :label="t('general.pluginReturnSeconds')"
        :hint="t('general.pluginReturnSecondsHint')"
      >
        <Input
          type="number"
          min="-1"
          max="86400"
          step="1"
          class="h-8 w-24 text-right"
          :aria-label="t('general.pluginReturnSeconds')"
          :model-value="draft.pluginReturnSeconds"
          @update:model-value="
            (value: string | number) => updateNumber('pluginReturnSeconds', value)
          "
          @blur="commitNumberInput('pluginReturnSeconds', $event)"
          @change="commitNumberInput('pluginReturnSeconds', $event)"
        />
      </SettingsRow>

      <SettingsRow :label="t('general.placeholder')">
        <Input
          v-model="draft.placeholder"
          maxlength="80"
          class="h-8 w-72"
          :placeholder="t('search.placeholder')"
        />
      </SettingsRow>

      <SettingsRow
        :label="t('general.pluginSessionIdle')"
        :hint="t('general.pluginSessionIdleHint')"
      >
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
          @blur="commitNumberInput('pluginSessionIdleMinutes', $event)"
          @change="commitNumberInput('pluginSessionIdleMinutes', $event)"
        />
      </SettingsRow>
    </SettingsGroup>

    <ClipboardHistoryPreferences
      v-show="matchesGeneralGroup('clipboardHistory', search)"
      :draft="draft.clipboardHistory"
    />

    <SettingsGroup v-show="matchesGeneralGroup('window', search)" :title="t('general.window')">
      <SettingsRow :label="t('general.alwaysOnTop')">
        <Switch v-model="draft.alwaysOnTop" :aria-label="t('general.alwaysOnTop')" />
      </SettingsRow>

      <SettingsRow :label="t('general.blur')">
        <Select v-model="draft.blurPolicy">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.blur.${draft.blurPolicy}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="always">{{ t("general.blur.always") }}</SelectItem>
            <SelectItem value="never">{{ t("general.blur.never") }}</SelectItem>
            <SelectItem value="delay">{{ t("general.blur.delay") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow v-if="!delayDisabled" :label="t('general.blurDelay')">
        <Input
          type="number"
          min="100"
          max="2000"
          step="50"
          class="h-8 w-24 text-right tabular-nums"
          :aria-label="t('general.blurDelay')"
          :model-value="draft.blurDelayMs"
          @update:model-value="(value: string | number) => updateNumber('blurDelayMs', value)"
          @blur="commitNumberInput('blurDelayMs', $event)"
          @change="commitNumberInput('blurDelayMs', $event)"
        />
      </SettingsRow>

      <SettingsRow :label="t('general.windowPosition')">
        <Select v-model="draft.windowPosition">
          <SelectTrigger class="h-8 w-44">
            <SelectValue>{{ t(`general.position.${draft.windowPosition}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="cursor">{{ t("general.position.cursor") }}</SelectItem>
            <SelectItem value="primary">{{ t("general.position.primary") }}</SelectItem>
            <SelectItem value="lastActive">{{ t("general.position.lastActive") }}</SelectItem>
            <SelectItem value="remember">{{ t("general.position.remember") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>

      <SettingsRow :label="t('general.windowTop')">
        <Input
          type="number"
          min="0"
          max="2000"
          step="1"
          class="h-8 w-24 text-right tabular-nums"
          :aria-label="t('general.windowTop')"
          :model-value="draft.windowTop"
          @update:model-value="(value: string | number) => updateNumber('windowTop', value)"
          @blur="commitNumberInput('windowTop', $event)"
          @change="commitNumberInput('windowTop', $event)"
        />
      </SettingsRow>

      <SettingsRow :label="t('general.logLevel')">
        <Select v-model="draft.logLevel">
          <SelectTrigger class="h-8 w-36">
            <SelectValue>{{ t(`general.logLevel.${draft.logLevel}`) }}</SelectValue>
          </SelectTrigger>
          <SelectContent position="popper" align="start">
            <SelectItem value="error">{{ t("general.logLevel.error") }}</SelectItem>
            <SelectItem value="warn">{{ t("general.logLevel.warn") }}</SelectItem>
            <SelectItem value="info">{{ t("general.logLevel.info") }}</SelectItem>
            <SelectItem value="debug">{{ t("general.logLevel.debug") }}</SelectItem>
          </SelectContent>
        </Select>
      </SettingsRow>
    </SettingsGroup>

    <SettingsGroup v-show="matchesGeneralGroup('index', search)" :title="t('general.index')">
      <SettingsRow>
        <template #label>
          <p class="text-sm">
            {{ indexing ? t("general.indexing") : t("general.indexCount", { count: appsCount }) }}
          </p>
          <p v-if="indexError" class="mt-0.5 text-xs text-destructive">
            {{ t("general.indexError", { message: indexError }) }}
          </p>
        </template>
        <Button variant="outline" size="sm" :disabled="reindexing || indexing" @click="reindex">
          <RefreshCw class="size-3.5" :class="reindexing ? 'animate-spin' : ''" />
          {{ t("general.reindex") }}
        </Button>
      </SettingsRow>

      <SettingsRow
        :label="t('general.fileSearch')"
        :hint="draft.fileSearchEnabled ? undefined : t('general.fileSearchDisabled')"
      >
        <Switch v-model="draft.fileSearchEnabled" />
      </SettingsRow>

      <div v-if="draft.fileSearchEnabled" class="sol-settings-block space-y-2">
        <div class="flex items-center justify-between gap-3">
          <p class="text-xs text-muted-foreground">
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
        <ul
          v-if="draft.fileSearchDirectories.length"
          class="divide-y divide-border overflow-hidden rounded-md border border-border"
        >
          <li
            v-for="root in draft.fileSearchDirectories"
            :key="root"
            class="flex items-center gap-2 px-3 py-1.5"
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
          </li>
        </ul>
        <p v-else class="text-xs text-muted-foreground">
          {{ t("general.fileSearchNoRoots") }}
        </p>
        <p v-if="draft.fileSearchDirectories.length" class="text-xs text-muted-foreground">
          {{
            t("general.fileSearchDirectoriesHint", {
              count: draft.fileSearchDirectories.length,
            })
          }}
        </p>
        <p v-if="fileRootError" class="text-xs text-destructive">{{ fileRootError }}</p>
        <p v-if="fileError" class="text-xs text-muted-foreground">{{ fileError }}</p>
      </div>

      <div class="sol-settings-block flex flex-wrap items-center justify-between gap-3">
        <div class="min-w-0">
          <p class="text-sm">{{ t("general.maintenance") }}</p>
          <p v-if="maintenanceNotice" class="mt-1 text-xs text-muted-foreground">
            {{ maintenanceNotice }}
          </p>
          <p v-if="maintenanceError" class="mt-1 text-xs text-destructive">
            {{ maintenanceError }}
          </p>
        </div>
        <div class="flex flex-wrap justify-end gap-2">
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
    </SettingsGroup>

    <BackupSettings v-show="matchesGeneralGroup('backup', search)" />

    <div
      v-show="matchesGeneralGroup('reset', search)"
      class="flex items-center justify-end px-1 pt-1"
    >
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
