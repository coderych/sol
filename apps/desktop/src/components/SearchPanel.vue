<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import {
  PhCaretDown as ChevronDown,
  PhCaretRight as ChevronRight,
  PhCopy as Copy,
  PhFolderOpen as FolderSearch,
  PhSpinnerGap as LoaderCircle,
  PhPushPin as Pin,
  PhPushPinSlash as PinOff,
  PhPlay as Play,
  PhArrowClockwise as RefreshCw,
  PhMagnifyingGlass as Search,
  PhTrash as Trash2,
} from "@phosphor-icons/vue";
import type { Event, UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview, type DragDropEvent } from "@tauri-apps/api/webview";
import {
  DEFAULT_SETTINGS,
  isPluginCommandId,
  bestMatches,
  groupResults,
  matchCommandContents,
  resolveTabCompletion,
  searchColumnar,
  normalizeQuery,
  compactQuery,
  type AppEntry,
  type AppIndexSnapshot,
  type CapsuleItem,
  type ClipboardSnapshot,
  type CommandDescriptor,
  type FileIndexSnapshot,
  type FileSearchHit,
  type InputCapsule,
  type SearchGroup,
  type SearchResult,
  type UsageRecord,
  type PinnedEntry,
  type PluginCommand,
  type PluginLauncherInput,
} from "@sol/core";
import { ActionBar, Kbd, ScrollArea } from "@sol/ui";
import AggregateResults from "@/components/AggregateResults.vue";
import ClipboardCapsule from "@/components/ClipboardCapsule.vue";
import EntityIcon from "@/components/EntityIcon.vue";
import ListResults from "@/components/ListResults.vue";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";
import { aggregateColumns, aggregateHeight } from "@/lib/aggregate-layout";
import { asHostError, host, listenHost } from "@/lib/host";
import { hostCommandDescriptors } from "@/lib/host-commands";
import {
  aggregateRows,
  groupSequence,
  moveInRows,
  moveLinear,
  resultIndex,
  selectionVisible,
} from "@/lib/result-navigation";
import { resolveSearchKey } from "@/lib/search-keyboard";
import { autoPasteWindowMs, clearSearchIdleDelay } from "@/lib/settings-time";

const props = defineProps<{ active: boolean }>();
const emit = defineEmits<{ "open-settings": [] }>();

const { t, language } = useI18n();
const store = useSettings();
const { snapshot, error: settingsError, ensureLoaded } = store;
const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);

type SearchStatus = "idle" | "loading" | "ready" | "error";

const query = ref("");
const resultsQuery = ref("");
const searchPending = ref(false);
const inputElement = ref<HTMLInputElement | null>(null);
const apps = shallowRef<AppEntry[]>([]);
const files = shallowRef<FileSearchHit[]>([]);
const pluginCommands = shallowRef<PluginCommand[]>([]);
type PluginSuggestionEntry = {
  command: PluginCommand;
  suggestion: { id: string; title: string; subtitle?: string; icon?: string; data?: unknown };
};
type PendingSearchRestore = {
  query: string;
  results: SearchResult[];
  groups: SearchGroup[];
  recentOnly: boolean;
  selectedIndex: number;
  contentHeight: number;
  suggestions: Array<[string, PluginSuggestionEntry]>;
  expiresAt: number;
};
const pluginSuggestionMap = new Map<string, PluginSuggestionEntry>();
/** 启动器打开插件后清空输入；短时间返回时恢复原结果，避免先闪出最近使用。 */
let pendingSearchRestore: PendingSearchRestore | undefined;
let preserveSelectionForQuery: string | undefined;
let suppressNextQuerySearch = false;
let restoredQuery: string | undefined;
let searchRestoreGeneration = 0;
const appsCount = ref(0);
const filesCount = ref(0);
const indexLoaded = ref(false);
const filesLoaded = ref(false);
const indexing = ref(false);
const indexError = ref<string | null>(null);
const fileIndexing = ref(false);
const fileError = ref<string | null>(null);
const status = ref<SearchStatus>("idle");
const results = shallowRef<SearchResult[]>([]);
const groups = shallowRef<SearchGroup[]>([]);
const pinnedResults = shallowRef<SearchResult[]>([]);
const pinnedEntries = shallowRef<PinnedEntry[]>([]);
const pinBusy = ref(false);
interface ContextMenuState {
  x: number;
  y: number;
  groupId: string | null;
  result: SearchResult | null;
}
const contextMenu = ref<ContextMenuState | null>(null);

function pinnedToResult(entry: PinnedEntry): SearchResult {
  const command =
    entry.kind === "command"
      ? commandDescriptors.value.find((command) => command.id === entry.target)
      : undefined;
  const app =
    entry.kind === "app"
      ? apps.value.find(
          (app) =>
            app.target.toLowerCase() === entry.target.toLowerCase() && app.args === entry.args,
        )
      : undefined;
  return {
    id: entry.key,
    kind: entry.kind,
    title: command?.name ?? app?.name ?? entry.title,
    subtitle: entry.kind === "command" ? null : entry.target,
    target: entry.target,
    section: "recent",
    baseScore: 0,
    score: 0,
    useCount: 0,
    lastUsedAt: null,
    appId: app?.id ?? null,
    commandId: entry.kind === "command" ? entry.target : null,
    iconUrl: command?.iconUrl ?? null,
    development: command?.development,
  };
}
async function loadPinned(): Promise<void> {
  try {
    pinnedEntries.value = await host.pinnedList();
    pinnedResults.value = pinnedEntries.value.map(pinnedToResult);
    scheduleSearch();
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

const recentOnly = ref(false);
const usage = ref<UsageRecord[]>([]);
const selectedIndex = ref(-1);
const actionError = ref<string | null>(null);
const liveMessage = ref("");

const composing = ref(false);
const pasteBusy = ref(false);
const executingId = ref<string | null>(null);
const capsuleItems = ref<CapsuleItem[]>([]);
const capsuleAuto = ref(false);
const expandedGroups = ref<string[]>([]);

let requestSequence = 0;
let searchController: AbortController | null = null;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let lastKeyboardNavAt = 0;
let clearTimer: ReturnType<typeof setTimeout> | undefined;
let lastQueryAt = 0;
let consumedClipboardRevision: number | undefined;
const unlisteners: UnlistenFn[] = [];
const panel = ref<HTMLElement | null>(null);
const panelWidth = ref(0);
let panelObserver: ResizeObserver | null = null;
let appliedHeight = 0;

const WINDOW_WIDTH = 720;

const aggregate = computed(() => settings.value.displayMode === "aggregate");
const showRecentActive = computed(() => aggregate.value && settings.value.showRecent);
const columns = computed(() => aggregateColumns(panelWidth.value || WINDOW_WIDTH));
const visiblePinnedResults = computed(() =>
  pinnedResults.value.filter(
    (result) =>
      result.kind !== "command" ||
      (!isPluginCommandId(result.target)
        ? settings.value.showHostCommands
        : commandDescriptors.value.some(
            (command) =>
              command.id === result.target &&
              settings.value.commandPreferences[result.target]?.enabled !== false,
          )),
  ),
);
const displayGroups = computed<Array<{ id: string; results: SearchResult[] }>>(() => {
  if (resultsQuery.value.trim()) {
    if (!aggregate.value) return groups.value;
    const best = bestMatches(results.value);
    return best.length > 0 ? [{ id: "best", results: best }, ...groups.value] : groups.value;
  }
  if (capsuleItems.value.length > 0) return groups.value;
  const normal = groups.value.filter((group) => group.results.length > 0);
  const pinned = visiblePinnedResults.value;
  return pinned.length > 0 ? [...normal, { id: "pinned", results: pinned }] : normal;
});
/** 聚合模式的下标按可见分组顺序排列，保证键盘导航与卡片位置一致。 */
const aggregateResults = computed<SearchResult[]>(() =>
  displayGroups.value.flatMap((group) => group.results),
);
const currentResults = computed(() => (aggregate.value ? aggregateResults.value : results.value));
const expanded = computed(
  () =>
    resultsQuery.value.length > 0 ||
    capsuleItems.value.length > 0 ||
    showRecentActive.value ||
    (aggregate.value && visiblePinnedResults.value.length > 0),
);

const platform = ref<string | null>(null);
const commandDescriptors = computed<CommandDescriptor[]>(() => [
  ...hostCommandDescriptors(t, language.value, platform.value),
  ...pluginCommands.value,
]);

async function loadPlugins(): Promise<void> {
  try {
    pluginCommands.value = await host.pluginsCommands();
    scheduleSearch();
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

const completionCandidates = computed(() =>
  commandDescriptors.value.flatMap(
    (command) =>
      command.matches?.flatMap((match) => (match.type === "keyword" ? [match.value] : [])) ?? [
        command.name,
      ],
  ),
);

const capsule = computed<InputCapsule | null>(() =>
  capsuleItems.value.length === 0 ? null : { revision: Date.now(), items: capsuleItems.value },
);
const capsuleText = computed(() =>
  capsuleItems.value
    .filter((item) => item.kind === "text")
    .map((item) => item.text)
    .join("\n"),
);
const contentText = computed(() => capsuleText.value || query.value);
const contentCommands = computed(() =>
  matchCommandContents(commandDescriptors.value, query.value, capsule.value),
);

const hotkeyWarning = computed(() => {
  const hotkey = snapshot.value?.hotkey;
  if (!hotkey || hotkey.registered) {
    return null;
  }
  return t("search.hotkeyFailed", { message: hotkey.error ?? t("shortcuts.unregistered") });
});
const settingsWarning = computed(() => {
  const issue = settingsError.value;
  return issue ? t("settings.loadFailed", { message: issue.message }) : null;
});
watch(
  [actionError, fileError, hotkeyWarning, settingsWarning, indexError],
  (messages, previous) => {
    messages.forEach((message, index) => {
      if (message && message !== previous[index]) {
        const body = index === 1 ? t("search.fileIndexWarning", { message }) : message;
        void host.notifyError(body).catch(() => undefined);
      }
    });
  },
);
const placeholder = computed(() => settings.value.placeholder.trim() || t("search.placeholder"));
const resultsMaxHeight = computed(() =>
  Math.min(aggregate.value ? Infinity : 320, aggregateMaxHeight.value),
);
const resultsHeight = computed(() => {
  if (status.value !== "ready") {
    return Math.min(resultsMaxHeight.value, 112);
  }
  const fallback = aggregate.value
    ? displayGroups.value.length === 0
      ? 112
      : aggregateHeight(
          displayGroups.value.map((group) => ({ id: group.id, count: group.results.length })),
          expandedGroups.value,
          columns.value,
          panelWidth.value || WINDOW_WIDTH,
          aggregateMaxHeight.value,
        )
    : currentResults.value.length > 0
      ? currentResults.value.length * 48 + 16
      : 112;
  return Math.min(resultsMaxHeight.value, contentHeight.value > 0 ? contentHeight.value : fallback);
});
const resultsOverflow = computed(() => contentHeight.value > resultsHeight.value);
const loadingLabel = computed(() =>
  indexing.value && appsCount.value === 0 ? t("search.indexing") : t("search.loading"),
);
const aggregateMaxHeight = ref(0);
let geometrySequence = 0;

async function refreshSearchGeometry(): Promise<void> {
  if (!props.active) return;
  const sequence = ++geometrySequence;
  try {
    const height = await host.windowSearchGeometry();
    if (sequence === geometrySequence) aggregateMaxHeight.value = height;
  } catch (cause) {
    if (sequence === geometrySequence) actionError.value = asHostError(cause).message;
  }
}
const selectedId = computed(() =>
  selectedIndex.value >= 0 ? `sol-result-${selectedIndex.value}` : undefined,
);
const selectedResult = computed(() =>
  selectedIndex.value >= 0 ? (currentResults.value[selectedIndex.value] ?? null) : null,
);
const showFooter = computed(
  () => expanded.value && status.value === "ready" && selectedResult.value !== null,
);
const selectedResultDetail = computed(() => {
  const item = selectedResult.value;
  if (!item) return "";
  if (settings.value.showResultPath && item.subtitle) return item.subtitle;
  if (item.kind === "file" || item.kind === "directory") return item.target;
  return t(`group.${item.section}`);
});
const hotkeyParts = computed(() =>
  settings.value.hotkey
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean),
);
const showRecentEmpty = computed(
  () => recentOnly.value && status.value === "ready" && currentResults.value.length === 0,
);
const visibleRows = computed(() =>
  aggregate.value
    ? aggregateRows(displayGroups.value, expandedGroups.value, columns.value, flatIndex)
    : [],
);
const contentHeight = ref(0);

function captureSearchRestore(text: string): PendingSearchRestore | undefined {
  if (!text.trim()) return undefined;
  return {
    query: text,
    results: results.value,
    groups: groups.value,
    recentOnly: recentOnly.value,
    selectedIndex: selectedIndex.value,
    contentHeight: contentHeight.value,
    suggestions: [...pluginSuggestionMap.entries()],
    expiresAt: Date.now() + 3200,
  };
}

function restoreSearchResults(text: string): void {
  const snapshot = pendingSearchRestore;
  if (!snapshot) return;
  pendingSearchRestore = undefined;
  if (snapshot.query !== text || Date.now() > snapshot.expiresAt || query.value === text) return;
  clearTimeout(searchTimer);
  searchController?.abort();
  requestSequence += 1;
  searchPending.value = false;
  searchRestoreGeneration += 1;
  resultsQuery.value = text;
  results.value = snapshot.results;
  groups.value = snapshot.groups;
  recentOnly.value = snapshot.recentOnly;
  selectedIndex.value = snapshot.selectedIndex;
  contentHeight.value = snapshot.contentHeight;
  status.value = "ready";
  preserveSelectionForQuery = text;
  restoredQuery = text;
  suppressNextQuerySearch = true;
  pluginSuggestionMap.clear();
  for (const [id, entry] of snapshot.suggestions) pluginSuggestionMap.set(id, entry);
}

/** 窗口尺寸必须与可见面板一致，避免截图/命中区域出现透明外边。 */
function syncWindowSize(): void {
  const element = panel.value;
  if (!props.active || !element) {
    return;
  }
  const rect = element.getBoundingClientRect();
  if (rect.width > 0) {
    panelWidth.value = element.clientWidth;
  }
  const scale = window.devicePixelRatio;
  const style = getComputedStyle(element);
  const borders =
    (parseFloat(style.borderTopWidth) || 0) + (parseFloat(style.borderBottomWidth) || 0);
  const bar = element.querySelector<HTMLElement>("[data-sol-search-bar]");
  const barHeight = bar ? bar.getBoundingClientRect().height || 56 : 56;
  const divider = element.querySelector("#sol-search-results")?.parentElement;
  const dividerHeight = divider ? parseFloat(getComputedStyle(divider).borderTopWidth) || 0 : 0;
  const footer = element.querySelector<HTMLElement>("[data-slot='action-bar']");
  const footerHeight = footer ? footer.getBoundingClientRect().height || 34 : 0;
  if (expanded.value && contentHeight.value === 0) {
    measureScroll();
  }
  const expected =
    barHeight + borders + (expanded.value ? resultsHeight.value + dividerHeight + footerHeight : 0);
  const height = Math.round(Math.max(rect.height, expected) * scale) / scale;
  if (height <= 0 || Math.round(height * scale) === Math.round(appliedHeight * scale)) {
    return;
  }
  appliedHeight = height;
  void host.windowSetSize(WINDOW_WIDTH, height, true).catch(() => undefined);
}

function measureScroll(): void {
  const viewport = document.querySelector<HTMLElement>(
    "#sol-search-results [data-reka-scroll-area-viewport]",
  );
  const content = viewport?.firstElementChild as HTMLElement | null;
  const measured = content?.getBoundingClientRect().height ?? 0;
  if (measured > 0) {
    contentHeight.value = Math.ceil(measured);
  }
}

function observePanel(): void {
  panelObserver?.disconnect();
  if (!panel.value) {
    return;
  }
  panelObserver = new ResizeObserver(syncWindowSize);
  panelObserver.observe(panel.value);
  syncWindowSize();
}

let inputSelection: {
  text: string;
  start: number;
  end: number;
  direction: "forward" | "backward" | "none";
} | null = null;

function rememberInputSelection(): void {
  const input = inputElement.value;
  if (!input) return;
  inputSelection = {
    text: input.value,
    start: input.selectionStart ?? input.value.length,
    end: input.selectionEnd ?? input.value.length,
    direction: input.selectionDirection ?? "none",
  };
}

function focusInput(): void {
  void nextTick(() => {
    const input = inputElement.value;
    if (!input) return;
    const saved = inputSelection?.text === input.value ? inputSelection : null;
    input.focus();
    input.setSelectionRange(
      saved?.start ?? input.value.length,
      saved?.end ?? input.value.length,
      saved?.direction ?? "none",
    );
  });
}
defineExpose({ focusInput });

let indexRevision = -1;
let filesRevision = -1;
let fileLoadSequence = 0;

function applyIndex(next: AppIndexSnapshot): void {
  if (next.revision < indexRevision) {
    return;
  }
  indexRevision = next.revision;
  indexLoaded.value = true;
  appsCount.value = next.count;
  indexing.value = next.indexing;
  indexError.value = next.error;
  scheduleSearch();
  if (!next.indexing && !next.error) {
    void loadUsage().then(() => scheduleSearch());
  }
}

function applyFiles(next: FileIndexSnapshot): void {
  if (next.revision < filesRevision) return;
  filesRevision = next.revision;
  filesLoaded.value = true;
  filesCount.value = next.count;
  fileIndexing.value = next.indexing;
  fileError.value = next.error;
  if (!next.indexing && !next.error) {
    void loadUsage().then(() => scheduleSearch());
  }
  scheduleSearch();
}

async function loadIndex(rescan = false): Promise<void> {
  try {
    applyIndex(rescan ? await host.appsRescan() : await host.appsList());
  } catch (cause) {
    indexError.value = asHostError(cause).message;
    status.value = "error";
  }
}

async function loadFiles(rescan = false): Promise<void> {
  const loadId = ++fileLoadSequence;
  try {
    const snapshot = rescan ? await host.filesRescan() : await host.filesState();
    if (loadId !== fileLoadSequence) return;
    applyFiles(snapshot);
  } catch (cause) {
    if (loadId !== fileLoadSequence) return;
    fileError.value = asHostError(cause).message;
    scheduleSearch();
  }
}

async function loadUsage(): Promise<void> {
  try {
    usage.value = await host.usageList(80);
  } catch {
    usage.value = [];
  }
}

function resetQuery(): void {
  clearTimeout(searchTimer);
  requestSequence += 1;
  contentHeight.value = 0;
  query.value = "";
  resultsQuery.value = "";
  searchPending.value = false;
  apps.value = [];
  files.value = [];
  results.value = [];
  groups.value = [];
  recentOnly.value = false;
  selectedIndex.value = -1;

  actionError.value = null;
  status.value = "idle";
}

function applyOutcome(outcome: ReturnType<typeof searchColumnar>, text: string): void {
  const preserveSelection =
    preserveSelectionForQuery === text && resultsQuery.value === text && selectedIndex.value >= 0;
  const previousSelectedId = currentResults.value[selectedIndex.value]?.id;
  const previousSelectedIndex = selectedIndex.value;
  preserveSelectionForQuery = undefined;
  contentHeight.value = 0;
  pluginSuggestionMap.clear();
  const decorated = outcome.results;
  resultsQuery.value = text;
  results.value = decorated;
  groups.value = outcome.groups;
  recentOnly.value = outcome.recentOnly;
  status.value = "ready";
  if (!preserveSelection || currentResults.value.length === 0) {
    selectedIndex.value = currentResults.value.length > 0 ? 0 : -1;
    return;
  }
  const matched = previousSelectedId
    ? currentResults.value.findIndex((result) => result.id === previousSelectedId)
    : -1;
  selectedIndex.value =
    matched >= 0 ? matched : Math.min(previousSelectedIndex, currentResults.value.length - 1);
}

async function appendPluginSuggestions(
  text: string,
  requestId: number,
  baseResults: SearchResult[],
): Promise<void> {
  if (!text.trim()) return;
  const providers = pluginCommands.value.filter((cmd) => cmd.suggest);
  if (providers.length === 0) return;
  const batches = await Promise.all(
    providers.map(async (cmd) => {
      try {
        const items = await host.searchPluginSuggestions(cmd.id, text);
        return items.map((item) => ({ cmd, item }));
      } catch {
        return [];
      }
    }),
  );
  if (requestId !== requestSequence) return;
  const extra: SearchResult[] = [];
  for (const batch of batches) {
    for (const { cmd, item } of batch) {
      const id = `suggest:${cmd.id}:${item.id}`;
      pluginSuggestionMap.set(id, { command: cmd, suggestion: item });
      extra.push({
        id,
        kind: "command",
        title: item.title,
        subtitle: item.subtitle ?? cmd.name,
        target: cmd.id,
        section: "commands",
        baseScore: 90,
        score: 90,
        useCount: 0,
        lastUsedAt: null,
        appId: null,
        commandId: cmd.id,
        iconUrl: item.icon || cmd.iconUrl,
        development: cmd.development,
      });
    }
  }
  if (extra.length === 0) return;
  const merged = [...baseResults, ...extra];
  results.value = merged;
  groups.value = groupResults(merged);
  if (selectedIndex.value < 0 && currentResults.value.length > 0) {
    selectedIndex.value = 0;
  }
}

function searchSnapshot(
  text: string,
  requestId: number,
  appCandidates: AppEntry[],
  fileCandidates: FileSearchHit[],
): ReturnType<typeof searchColumnar> {
  return searchColumnar({
    query: text,
    apps: appCandidates,
    files: settings.value.fileSearchEnabled ? fileCandidates : [],
    commands: commandDescriptors.value,
    usage: usage.value,
    capsule: capsule.value,
    showHostCommands: settings.value.showHostCommands,
    showRecent: showRecentActive.value,
    commandPreferences: settings.value.commandPreferences,
    limit: settings.value.maxResults,
    requestId,
    signal: searchController?.signal,
    now: Date.now(),
  });
}

async function runSearch(text: string, requestId: number): Promise<void> {
  if (requestId !== requestSequence) return;
  try {
    const normalized = normalizeQuery(text);
    const candidates = await host.searchCandidates(normalized, compactQuery(normalized), [
      ...usage.value
        .filter((record) => record.kind === "app")
        .map((record) => record.target.toLowerCase()),
      ...pinnedEntries.value
        .filter((entry) => entry.kind === "app")
        .map((entry) => entry.target.toLowerCase()),
    ]);
    if (requestId !== requestSequence) return;
    apps.value = candidates.apps;
    files.value = candidates.files;
    pinnedResults.value = pinnedEntries.value.map(pinnedToResult);
    const outcome = searchSnapshot(text, requestId, apps.value, files.value);
    if (requestId !== requestSequence) {
      return;
    }
    searchPending.value = false;
    applyOutcome(outcome, text);
    void appendPluginSuggestions(text, requestId, outcome.results);
  } catch (cause) {
    if (requestId !== requestSequence) return;
    searchPending.value = false;
    actionError.value = asHostError(cause).message;
    if (capsule.value || contentCommands.value.length > 0) {
      applyOutcome(searchSnapshot(text, requestId, [], []), text);
    } else {
      status.value = "error";
    }
  }
}

function retrySearch(): void {
  void Promise.all([loadIndex(true), loadFiles(true)]);
}

function scheduleSearch(keepResults = false): void {
  clearTimeout(searchTimer);
  searchController?.abort();
  searchController = new AbortController();
  const text = query.value;
  const requestId = ++requestSequence;
  const indexUnavailable =
    indexError.value || (settings.value.fileSearchEnabled && fileError.value);
  const indexPending =
    !indexLoaded.value ||
    (settings.value.fileSearchEnabled && !filesLoaded.value) ||
    (indexing.value && appsCount.value === 0) ||
    (settings.value.fileSearchEnabled && fileIndexing.value && filesCount.value === 0);

  // 内容匹配只依赖当前输入，不等待应用/文件索引或数据库候选。
  if (capsule.value || (contentCommands.value.length > 0 && (indexUnavailable || indexPending))) {
    searchPending.value = false;
    applyOutcome(searchSnapshot(text, requestId, text.trim() ? [] : apps.value, []), text);
    if (!text.trim() || indexUnavailable || indexPending) return;
    keepResults = true;
  }

  if (text.trim().length === 0 && capsuleItems.value.length === 0) {
    searchPending.value = false;
    if (!keepResults || resultsQuery.value.trim().length > 0) {
      apps.value = [];
      files.value = [];
      resultsQuery.value = "";
      results.value = [];
      groups.value = [];
      selectedIndex.value = -1;
    }

    if (!showRecentActive.value && (!aggregate.value || visiblePinnedResults.value.length === 0)) {
      resultsQuery.value = "";
      results.value = [];
      groups.value = [];
      recentOnly.value = false;
      selectedIndex.value = -1;
      status.value = "idle";
      return;
    }
    void runSearch(text, requestId);
    return;
  }

  if (!keepResults) {
    results.value = [];
    groups.value = [];
    selectedIndex.value = -1;
    resultsQuery.value = text;
    status.value = "loading";
  }
  if (indexUnavailable) {
    searchPending.value = false;
    results.value = [];
    groups.value = [];
    selectedIndex.value = -1;
    resultsQuery.value = text;
    status.value = "error";
    return;
  }
  if (indexPending) {
    searchPending.value = true;
    status.value = "loading";
    return;
  }
  searchPending.value = true;
  searchTimer = setTimeout(
    () => {
      if (status.value !== "ready") {
        resultsQuery.value = text;
        status.value = "loading";
      }
      void runSearch(text, requestId);
    },
    text.trim() ? 150 : 0,
  );
}

function select(index: number, fromPointer = false): void {
  if (index < 0 || index >= currentResults.value.length) {
    return;
  }
  // 键盘滚动时指针会停在原行上；短暂忽略悬停，避免覆盖键盘选中。
  if (fromPointer && performance.now() - lastKeyboardNavAt < 300) {
    return;
  }
  if (index === selectedIndex.value) {
    return;
  }
  selectedIndex.value = index;
  liveMessage.value = t("search.selected", {
    index: index + 1,
    count: currentResults.value.length,
  });
  void nextTick(() => {
    document.getElementById(`sol-result-${index}`)?.scrollIntoView({ block: "nearest" });
  });
}

function selectByKeyboard(index: number): void {
  lastKeyboardNavAt = performance.now();
  select(index);
}

function flatIndex(id: string, groupId: string): number {
  return resultIndex(displayGroups.value, groupId, id);
}

function moveVertical(delta: 1 | -1): void {
  if (currentResults.value.length === 0) {
    return;
  }
  if (!aggregate.value) {
    selectByKeyboard(moveLinear(selectedIndex.value, delta, currentResults.value.length));
    return;
  }
  const next = moveInRows(visibleRows.value, selectedIndex.value, delta === 1 ? "down" : "up");
  if (next >= 0 && next !== selectedIndex.value) {
    selectByKeyboard(next);
  }
}

function moveHorizontal(delta: 1 | -1): void {
  if (!aggregate.value) {
    return;
  }
  const sequence = groupSequence(
    displayGroups.value,
    selectedIndex.value,
    expandedGroups.value,
    columns.value,
  );
  const position = sequence.indexOf(selectedIndex.value);
  const next = sequence[moveLinear(position, delta, sequence.length)] ?? selectedIndex.value;
  if (next !== selectedIndex.value) {
    selectByKeyboard(next);
  }
}

function toggleGroup(id: string): void {
  expandedGroups.value = expandedGroups.value.includes(id)
    ? expandedGroups.value.filter((item) => item !== id)
    : [...expandedGroups.value, id];
  void nextTick(() => {
    const first = visibleRows.value[0]?.[0];
    if (!selectionVisible(visibleRows.value, selectedIndex.value) && first !== undefined) {
      select(first);
    }
    syncWindowSize();
    focusInput();
  });
}

function menuPosition(event: MouseEvent, height: number): { x: number; y: number } {
  return {
    x: Math.min(event.clientX, Math.max(0, window.innerWidth - 176)),
    y: Math.min(event.clientY, Math.max(0, window.innerHeight - height)),
  };
}

function openGroupMenu(id: string, event: MouseEvent): void {
  contextMenu.value = { groupId: id, result: null, ...menuPosition(event, 58) };
}

function openResultMenu(result: SearchResult, event: MouseEvent): void {
  contextMenu.value = { groupId: null, result, ...menuPosition(event, 200) };
}

function closeContextMenu(): void {
  contextMenu.value = null;
}

function isPinnedResult(id: string): boolean {
  return pinnedResults.value.some((result) => result.id === id);
}

function resultHasPath(result: SearchResult): boolean {
  return (
    (result.kind === "app" || result.kind === "file" || result.kind === "directory") &&
    result.target.length > 0
  );
}

function resultActionLabel(result: SearchResult): string {
  return result.kind === "command" ? t("search.runResult") : t("search.openResult");
}

function runMenuResult(result: SearchResult): void {
  const index = currentResults.value.findIndex((item) => item.id === result.id);
  closeContextMenu();
  if (index >= 0) {
    void execute(index);
  }
}

async function revealMenuResult(result: SearchResult): Promise<void> {
  try {
    await host.revealTarget(result.target);
    closeContextMenu();
    actionError.value = null;
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

async function copyMenuResult(result: SearchResult): Promise<void> {
  const text = result.kind === "command" ? result.title : result.target;
  try {
    await host.clipboardWriteText(text);
    liveMessage.value = t("search.copied");
    closeContextMenu();
    actionError.value = null;
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

async function removeUsageResult(result: SearchResult): Promise<void> {
  try {
    await host.usageRemove(result.id);
    await loadUsage();
    closeContextMenu();
    actionError.value = null;
    scheduleSearch();
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

async function togglePinnedResult(result: SearchResult): Promise<void> {
  if (pinBusy.value) return;
  pinBusy.value = true;
  try {
    const app = apps.value.find((app) => app.id === result.appId);
    const entry = {
      key: result.id,
      kind: result.kind,
      title: result.title,
      target: result.target,
      args: app?.args ?? "",
    };
    pinnedEntries.value = await host.pinnedSet(entry, !isPinnedResult(result.id));
    pinnedResults.value = pinnedEntries.value.map(pinnedToResult);
    closeContextMenu();
    scheduleSearch();
    await nextTick();
    syncWindowSize();
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  } finally {
    pinBusy.value = false;
  }
}

function handleDocumentPointer(event: MouseEvent): void {
  if (!contextMenu.value) {
    return;
  }
  const target = event.target as HTMLElement | null;
  if (target && !target.closest("[data-context-menu]")) {
    closeContextMenu();
  }
}

function plainFromHtml(html: string): string {
  return new DOMParser().parseFromString(html, "text/html").body.textContent?.trim() ?? "";
}

function itemFromSnapshot(target: ClipboardSnapshot): CapsuleItem | null {
  const id = `clip-${target.revision}`;
  if (target.files.length > 0) {
    return {
      kind: "files",
      id,
      paths: [...target.files],
      tokens: [...target.fileTokens],
      kinds: target.fileKinds,
    };
  }
  if (target.imagePath) {
    return {
      kind: "image",
      id,
      path: target.imagePath,
      token: target.imageToken ?? undefined,
      thumbPath: target.imageThumbPath,
      width: target.imageWidth ?? 0,
      height: target.imageHeight ?? 0,
    };
  }
  const text = target.text ?? (target.html ? plainFromHtml(target.html) : null);
  if (text) {
    return { kind: "text", id, text, html: target.html, rtf: target.rtf };
  }
  return null;
}

function releaseItemMedia(item: CapsuleItem): void {
  if (item.kind === "files") {
    for (const token of item.tokens) {
      void host.revokePathToken(token).catch(() => undefined);
    }
    return;
  }
  if (item.kind !== "image") {
    return;
  }
  for (const path of [item.path, item.thumbPath]) {
    if (path) {
      void host.releaseCachedAsset(path).catch(() => undefined);
    }
  }
}

function releaseCapsuleMedia(): void {
  for (const item of capsuleItems.value) {
    releaseItemMedia(item);
  }
}

function addSnapshot(target: ClipboardSnapshot, automatic: boolean): boolean {
  const item = itemFromSnapshot(target);
  if (!item) {
    return false;
  }
  if (capsuleItems.value.some((existing) => existing.id === item.id && existing.kind === item.kind))
    return true;
  if (automatic && !capsuleAuto.value && capsuleItems.value.length > 0) {
    return false;
  }
  releaseCapsuleMedia();
  capsuleItems.value = [item];
  capsuleAuto.value = automatic;
  liveMessage.value = t("search.capsuleAdded");
  return true;
}

function clearCapsule(): void {
  releaseCapsuleMedia();
  capsuleItems.value = [];
  capsuleAuto.value = false;
}

const TEXT_CAPSULE_LIMIT = 30;

/** 短文本直接进入输入框；超过 30 字生成可点击转换的胶囊。 */
function needsTextCapsule(text: string): boolean {
  return [...text].length > TEXT_CAPSULE_LIMIT;
}

function removeCapsuleItem(index: number): void {
  const item = capsuleItems.value[index];
  if (!item) {
    return;
  }
  releaseItemMedia(item);
  capsuleItems.value = capsuleItems.value.filter((_entry, position) => position !== index);
  if (capsuleItems.value.length === 0) {
    capsuleAuto.value = false;
  }
  focusInput();
}

function activateCapsule(index: number): void {
  const item = capsuleItems.value[index];
  if (!item) {
    return;
  }
  if (item.kind === "text") {
    releaseItemMedia(item);
    capsuleItems.value = capsuleItems.value.filter((_entry, position) => position !== index);
    if (capsuleItems.value.length === 0) {
      capsuleAuto.value = false;
    }
    query.value = item.text;
  }
  focusInput();
}

function withinAutoPasteWindow(target: ClipboardSnapshot): boolean {
  const seconds = settings.value.autoPasteSeconds;
  if (
    seconds <= 0 ||
    target.baseline ||
    target.capturedAt <= 0 ||
    target.revision === consumedClipboardRevision
  ) {
    return false;
  }
  return Date.now() - target.capturedAt <= autoPasteWindowMs(seconds);
}

/** 时间窗内复制的文本直接进入搜索框，图片与文件生成输入胶囊。 */
async function maybeAutoPaste(): Promise<void> {
  if (settings.value.autoPasteSeconds <= 0) {
    return;
  }
  try {
    const latest = await host.clipboardLatest();
    if (!withinAutoPasteWindow(latest)) {
      return;
    }
    if (latest.files.length === 0 && !latest.imagePath) {
      const text = latest.text ?? (latest.html ? plainFromHtml(latest.html) : "");
      if (text) {
        if (needsTextCapsule(text)) {
          if (addSnapshot(latest, true)) consumedClipboardRevision = latest.revision;
        } else if (
          query.value.trim().length === 0 &&
          (capsuleItems.value.length === 0 || capsuleAuto.value)
        ) {
          clearCapsule();
          query.value = text;
          consumedClipboardRevision = latest.revision;
        }
      }
      return;
    }
    if (addSnapshot(latest, true)) consumedClipboardRevision = latest.revision;
  } catch {
    // 剪贴板不可用时保持当前输入，不生成空胶囊。
  }
}

function clearClearTimer(): void {
  clearTimeout(clearTimer);
  clearTimer = undefined;
}

/** 自动清空只作用于未确认的查询；“立即”在窗口隐藏时处理。 */
function armClearTimer(): void {
  clearClearTimer();
  const delay = clearSearchIdleDelay(settings.value.clearSearchIdle);
  if (delay === null || delay === 0 || !props.active || query.value.trim().length === 0) {
    return;
  }
  const remaining = delay - (Date.now() - lastQueryAt);
  if (remaining <= 0) {
    resetQuery();
    focusInput();
    return;
  }
  clearTimer = setTimeout(() => {
    if (props.active && query.value.trim().length > 0) {
      resetQuery();
      focusInput();
    }
  }, remaining);
}

function handleHidden(): void {
  rememberInputSelection();
  clearClearTimer();
  restoredQuery = undefined;
  if (settings.value.clearSearchIdle === "immediate" && query.value.trim().length > 0) {
    resetQuery();
  }
}

async function handleShown(): Promise<void> {
  if (!props.active) {
    return;
  }
  const policy = settings.value.clearSearchIdle;
  if ((policy === "onShow" || policy === "immediate") && query.value.length > 0) {
    resetQuery();
  }
  focusInput();
  await loadUsage();
  if (restoredQuery !== query.value || query.value.trim().length === 0) {
    scheduleSearch(status.value === "ready" && resultsQuery.value === query.value);
    await maybeAutoPaste();
  }
  armClearTimer();
  await nextTick();
  observePanel();
}

async function manualPaste(): Promise<void> {
  if (pasteBusy.value) {
    return;
  }
  pasteBusy.value = true;
  actionError.value = null;
  try {
    const latest = await host.clipboardRead();
    consumedClipboardRevision = latest.revision;
    if (latest.files.length === 0 && !latest.imagePath) {
      const text = latest.text ?? (latest.html ? plainFromHtml(latest.html) : "");
      if (!text) {
        actionError.value = t("search.clipboardEmpty");
      } else if (needsTextCapsule(text)) {
        addSnapshot(latest, false);
      } else {
        clearCapsule();
        query.value = text;
      }
    } else if (!addSnapshot(latest, false)) {
      actionError.value = t("search.clipboardEmpty");
    }
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  } finally {
    pasteBusy.value = false;
    focusInput();
  }
}

function commandQuery(result: SearchResult): string | undefined {
  if (result.commandId === "sol:open-url") {
    return contentText.value.trim();
  }
  if (PATH_COMMAND_IDS.includes(result.commandId ?? "")) {
    return (
      capsuleItems.value
        .filter((item) => item.kind === "files")
        .flatMap((item) => item.paths)
        .join("\n") || contentText.value.trim()
    );
  }
  return undefined;
}

const PATH_COMMAND_IDS = [
  "sol:open-path",
  "sol:open-file",
  "sol:open-directory",
  "sol:reveal-path",
  "sol:copy-path",
];

function hideAfterCommand(id: string): boolean {
  return ["sol:open-url", ...PATH_COMMAND_IDS].includes(id) || id.startsWith("sol:system:");
}

async function execute(index: number): Promise<void> {
  if (searchPending.value || status.value !== "ready" || executingId.value !== null) {
    return;
  }
  const result = currentResults.value[index];
  if (!result) {
    return;
  }
  clearClearTimer();
  executingId.value = result.id;

  actionError.value = null;
  if (result.kind === "app" && !result.appId) {
    actionError.value = t("search.targetMissing");
    executingId.value = null;
    return;
  }
  const clearQuery = settings.value.clearQueryAfterLaunch;
  try {
    if (
      result.kind === "command" &&
      pluginCommands.value.some((command) => command.id === result.commandId)
    ) {
      const suggested = pluginSuggestionMap.get(result.id);
      if (suggested) {
        const shouldEnter = await host.selectPluginSuggestion(
          suggested.command.id,
          query.value,
          suggested.suggestion,
        );
        if (!shouldEnter) {
          if (clearQuery) {
            resetQuery();
            clearCapsule();
            scheduleSearch();
          }
          return;
        }
      }
      const text = capsuleItems.value.find((item) => item.kind === "text");
      const image = capsuleItems.value.find((item) => item.kind === "image");
      const paths = capsuleItems.value.filter((item) => item.kind === "files");
      if (image && !image.token) throw new Error(t("search.imageExpired"));
      const input: PluginLauncherInput | undefined = image
        ? { kind: "image", pathToken: image.token! }
        : text
          ? {
              kind: "text",
              text: text.text,
              html: text.html ?? undefined,
              rtf: text.rtf ?? undefined,
            }
          : paths.length
            ? {
                kind: "paths",
                items: paths.flatMap((item) =>
                  item.paths.map((path, index) => ({
                    kind: item.kinds?.[index] ?? "file",
                    pathToken: item.tokens[index]!,
                    name: path.split(/[\\/]/).filter(Boolean).at(-1) ?? path,
                    displayPath: path,
                    availability: "available" as const,
                  })),
                ),
              }
            : undefined;
      pendingSearchRestore = clearQuery ? captureSearchRestore(query.value) : undefined;
      const restoreGeneration = searchRestoreGeneration;
      const outcome = await host.pluginsRun(result.commandId!, query.value, input);
      if (searchRestoreGeneration !== restoreGeneration) {
        pendingSearchRestore = undefined;
        return;
      }
      if (outcome.type !== "ui") pendingSearchRestore = undefined;
      if (clearQuery) {
        resetQuery();
        clearCapsule();
      }
      await loadUsage();
      if (clearQuery) scheduleSearch();
      if (outcome.type === "script" && outcome.afterSuccess === "hide") {
        await host.windowHide();
      } else if (outcome.type === "script" && props.active) {
        focusInput();
      }
      return;
    }
    if (result.kind === "app") {
      await host.appsLaunch(result.appId!);
    } else if (result.kind === "file" || result.kind === "directory") {
      await host.filesOpen(result.target);
    } else {
      if (PATH_COMMAND_IDS.includes(result.commandId!)) {
        const tokens = capsuleItems.value
          .filter((item) => item.kind === "files")
          .flatMap((item) => item.tokens);
        await host.commandsRun(result.commandId!, commandQuery(result), result.title, tokens);
      } else {
        await host.commandsRun(result.commandId!, commandQuery(result), result.title);
      }
    }
    const hide =
      result.kind === "app" ||
      result.kind === "file" ||
      result.kind === "directory" ||
      (result.commandId !== null && hideAfterCommand(result.commandId));
    if (clearQuery) {
      resetQuery();
      clearCapsule();
    }
    await loadUsage();
    if (clearQuery && !hide) scheduleSearch();
    if (hide) {
      await host.windowHide();
    } else if (
      result.kind === "command" &&
      result.commandId !== "sol:settings" &&
      result.commandId !== "sol:quit"
    ) {
      focusInput();
    }
  } catch (cause) {
    pendingSearchRestore = undefined;
    const issue = asHostError(cause);
    const key = result.kind === "command" ? "search.commandFailed" : "search.launchFailed";
    actionError.value = t(key, { message: issue.detail ?? issue.message });
    if (result.kind === "app" || result.kind === "file" || result.kind === "directory") {
      await loadUsage();
      scheduleSearch();
    }
    focusInput();
  } finally {
    executingId.value = null;
  }
}

function handleEscape(): void {
  if (query.value.length > 0) {
    resetQuery();
    focusInput();
    return;
  }
  if (capsuleItems.value.length > 0) {
    clearCapsule();
    focusInput();
    return;
  }
  void host.windowEscape();
}

function completeQuery(): void {
  const completion = resolveTabCompletion(query.value, completionCandidates.value);
  if (completion) {
    query.value = completion;
    focusInput();
  }
}

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    target.closest("input, textarea, select, [contenteditable='true']") !== null
  );
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    target.closest("button, a, [role='option'], [role='listbox']") !== null
  );
}

/** 窗口已聚焦但输入框失焦时，任意可打印字符直接进入搜索框。 */
function typeIntoSearch(event: KeyboardEvent): void {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.ctrlKey ||
    event.metaKey ||
    event.altKey
  ) {
    return;
  }
  if (isEditableTarget(event.target)) {
    return;
  }
  if (event.key === "Process" || event.key === "Unidentified") {
    inputElement.value?.focus();
    return;
  }
  if (event.key.length !== 1) {
    return;
  }
  if (event.key === " " && isInteractiveTarget(event.target)) {
    return;
  }
  event.preventDefault();
  const input = inputElement.value;
  if (!input) {
    return;
  }
  input.focus();
  query.value = `${query.value}${event.key}`;
  void nextTick(() => input.setSelectionRange(query.value.length, query.value.length));
}

function onKeydown(event: KeyboardEvent): void {
  if (!props.active) {
    return;
  }
  if (contextMenu.value && event.key === "Escape") {
    event.preventDefault();
    closeContextMenu();
    return;
  }
  const action = resolveSearchKey(event, composing.value, query.value, settings.value.spaceToOpen);
  if (
    action.type !== "ignore" &&
    event.key === "Backspace" &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    query.value.length === 0 &&
    capsuleItems.value.length > 0
  ) {
    const target = event.target as HTMLElement | null;
    if (isEditableTarget(target) && target !== inputElement.value) return;
    event.preventDefault();
    if (!event.repeat) removeCapsuleItem(capsuleItems.value.length - 1);
    return;
  }
  switch (action.type) {
    case "ignore":
      if (event.key === "Enter") {
        event.preventDefault();
      }
      return;
    case "escape":
      event.preventDefault();
      if (event.repeat) return;
      handleEscape();
      return;
    case "move":
      if (!expanded.value || status.value !== "ready" || currentResults.value.length === 0) {
        return;
      }
      event.preventDefault();
      moveVertical(action.delta);
      return;
    case "move-horizontal":
      if (aggregate.value && expanded.value && status.value === "ready") {
        event.preventDefault();
        moveHorizontal(action.delta);
      }
      return;
    case "complete":
      event.preventDefault();
      completeQuery();
      return;
    case "paste":
      event.preventDefault();
      void manualPaste();
      return;
    case "quick":
      if (status.value === "ready") {
        event.preventDefault();
        void execute(action.index);
      }
      return;
    case "execute":
      if (
        event.key === " " &&
        event.target !== inputElement.value &&
        (isEditableTarget(event.target) || isInteractiveTarget(event.target))
      ) {
        return;
      }
      if (expanded.value && status.value === "ready" && selectedIndex.value >= 0) {
        event.preventDefault();
        if (event.key === " " && event.repeat) return;
        void execute(selectedIndex.value);
      }
      return;
    case "none":
      typeIntoSearch(event);
      return;
    default:
      return;
  }
}

async function handleDragDrop(event: Event<DragDropEvent>): Promise<void> {
  const payload = event.payload;
  if (payload.type === "enter") {
    void host.windowSetBlurSuppressed(true).catch(() => undefined);
    return;
  }
  if (payload.type === "leave") {
    void host.windowSetBlurSuppressed(false).catch(() => undefined);
    return;
  }
  if (payload.type !== "drop") {
    return;
  }
  void host.windowSetBlurSuppressed(false).catch(() => undefined);
  if (payload.paths.length === 0) {
    return;
  }
  try {
    const inspected = await host.pathsInspect(payload.paths);
    const valid = inspected.filter(
      (entry) =>
        (entry.kind === "file" || entry.kind === "directory") && typeof entry.token === "string",
    );
    const invalid = inspected.length - valid.length;
    if (invalid > 0) {
      actionError.value = t("search.dropInvalid", { count: invalid });
    }
    if (valid.length > 0) {
      capsuleItems.value = [
        ...capsuleItems.value,
        {
          kind: "files",
          id: `drop-${Date.now()}`,
          paths: valid.map((entry) => entry.path),
          tokens: valid.map((entry) => entry.token!),
          kinds: valid.map((entry) => (entry.kind === "directory" ? "folder" : "file")),
        },
      ];
      capsuleAuto.value = false;
      focusInput();
    }
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

function handleClipboardCleared(): void {
  clearCapsule();
}

watch(query, () => {
  closeContextMenu();
  lastQueryAt = query.value.trim().length > 0 ? Date.now() : 0;
  if (suppressNextQuerySearch) {
    suppressNextQuerySearch = false;
  } else {
    restoredQuery = undefined;
    scheduleSearch(true);
  }
  armClearTimer();
});
watch(language, () => scheduleSearch());
watch(capsuleItems, () => scheduleSearch(), { deep: true });
watch(resultsQuery, () => {
  expandedGroups.value = [];
});
watch(columns, () => {
  const first = visibleRows.value[0]?.[0];
  if (first !== undefined && !selectionVisible(visibleRows.value, selectedIndex.value)) {
    select(first);
  }
});
watch(
  () => settings.value.displayMode,
  () => {
    expandedGroups.value = [];
    scheduleSearch();
    void nextTick(syncWindowSize);
  },
);
watch(
  [status, results, groups, expandedGroups, columns, aggregate],
  () => {
    if (!expanded.value || status.value !== "ready") {
      contentHeight.value = 0;
    } else {
      measureScroll();
    }
    syncWindowSize();
  },
  { flush: "post" },
);
watch(
  [expanded, resultsHeight, columns],
  () => {
    syncWindowSize();
  },
  { flush: "post" },
);
watch(
  () => [
    settings.value.maxResults,
    settings.value.showHostCommands,
    settings.value.fileSearchEnabled,
    settings.value.fileSearchDirectories,
    settings.value.commandPreferences,
  ],
  () => scheduleSearch(),
);
watch(
  () => settings.value.showRecent,
  () => scheduleSearch(),
);
watch(
  () => props.active,
  (active) => {
    if (active) {
      appliedHeight = 0;
      void refreshSearchGeometry();
      focusInput();
      void nextTick(observePanel);
      armClearTimer();
      // 从设置页返回或重新唤起时补拉历史，避免空查询误显示“暂无最近使用”。
      void loadUsage().then(() => {
        if (query.value.trim().length === 0) {
          scheduleSearch();
        }
      });
    } else {
      geometrySequence++;
      clearClearTimer();
      appliedHeight = 0;
    }
  },
);

let disposed = false;
function trackListener(unlisten: UnlistenFn): void {
  if (disposed) {
    unlisten();
    return;
  }
  unlisteners.push(unlisten);
}

onMounted(async () => {
  document.addEventListener("keydown", onKeydown, true);
  document.addEventListener("mousedown", handleDocumentPointer);
  await ensureLoaded();
  if (disposed) return;
  await refreshSearchGeometry();
  if (disposed) return;
  await loadUsage();
  if (disposed) return;
  const hostListeners: Array<() => Promise<UnlistenFn>> = [
    () => listenHost<AppIndexSnapshot>("apps:indexed", applyIndex),
    () => listenHost("files:indexed", () => void loadFiles()),
    () => listenHost("pins:changed", () => void loadPinned()),
    () => listenHost("plugins:changed", () => void loadPlugins()),
    () =>
      listenHost<string>("quick:search", (text) => {
        restoreSearchResults(text);
        query.value = text;
        focusInput();
      }),
    () =>
      listenHost<string>("quick:failed", (message) => {
        actionError.value = message;
      }),
    () =>
      listenHost("window:shown", () => {
        void refreshSearchGeometry();
        void handleShown();
      }),
    () => listenHost("window:geometry-changed", () => void refreshSearchGeometry()),
    () => listenHost("window:hidden", handleHidden),
    () => listenHost<number>("clipboard:cleared", handleClipboardCleared),
    () => getCurrentWebview().onDragDropEvent(handleDragDrop),
  ];
  for (const subscribe of hostListeners) {
    const stop = await subscribe();
    trackListener(stop);
    if (disposed) return;
  }
  await Promise.all([
    loadIndex(),
    loadFiles(),
    loadPinned(),
    loadPlugins(),
    host
      .appInfo?.()
      .then((info) => {
        if (!disposed) platform.value = info.platform;
      })
      .catch(() => undefined),
  ]);
  if (disposed) return;
  scheduleSearch();
  await nextTick();
  if (disposed) return;
  observePanel();
  if (props.active) {
    await handleShown();
  }
});

onBeforeUnmount(() => {
  disposed = true;
  clearTimeout(searchTimer);
  searchController?.abort();
  geometrySequence++;
  requestSequence++;
  fileLoadSequence++;
  releaseCapsuleMedia();
  document.removeEventListener("keydown", onKeydown, true);
  document.removeEventListener("mousedown", handleDocumentPointer);
  clearClearTimer();
  panelObserver?.disconnect();
  for (const unlisten of unlisteners) {
    unlisten();
  }
  unlisteners.length = 0;
});
</script>

<template>
  <div class="flex h-full w-full items-start justify-center" data-tauri-drag-region>
    <section
      ref="panel"
      class="sol-surface sol-search-surface flex max-h-full w-full flex-col overflow-hidden"
      :data-expanded="expanded"
      :class="
        settings.animationsEnabled
          ? 'transition-[border-radius] duration-[250ms] ease-out'
          : 'transition-none'
      "
    >
      <div
        data-sol-search-bar
        class="flex h-[var(--search-height)] shrink-0 items-center gap-3 pl-6 pr-2.5"
        data-tauri-drag-region="deep"
      >
        <span class="sol-search-icon shrink-0" :data-expanded="expanded" aria-hidden="true">
          <Search class="size-5 shrink-0 text-muted-foreground" />
        </span>
        <div
          v-if="capsuleItems.length"
          class="flex max-w-[38%] shrink-0 items-center gap-1.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <ClipboardCapsule
            :items="capsuleItems"
            @remove="removeCapsuleItem"
            @activate="activateCapsule"
          />
        </div>
        <input
          ref="inputElement"
          v-model="query"
          data-sol-search-input
          class="sol-result-text h-full min-w-[96px] flex-1 bg-transparent text-foreground outline-none placeholder:text-muted-foreground/70"
          :placeholder="placeholder"
          :aria-label="t('search.aria')"
          role="combobox"
          aria-autocomplete="list"
          aria-controls="sol-search-results"
          :aria-expanded="expanded"
          :aria-activedescendant="selectedId"
          autocomplete="off"
          autocorrect="off"
          autocapitalize="off"
          spellcheck="false"
          @input="rememberInputSelection"
          @select="rememberInputSelection"
          @keyup="rememberInputSelection"
          @click="rememberInputSelection"
          @blur="rememberInputSelection"
          @compositionstart="composing = true"
          @compositionend="composing = false"
        />
        <span
          v-if="settings.showHotkeyHint && !expanded && !capsuleItems.length"
          class="hidden shrink-0 items-center gap-1 sm:inline-flex"
        >
          <Kbd v-for="part in hotkeyParts" :key="part" size="sm">{{ part }}</Kbd>
        </span>
        <LoaderCircle
          v-if="status === 'loading'"
          class="size-4 shrink-0 animate-spin text-muted-foreground"
          aria-hidden="true"
        />
        <button
          type="button"
          class="group/brand sol-icon-button size-9 shrink-0 rounded-full"
          :aria-label="t('search.openSettings')"
          :title="t('search.openSettings')"
          @click="emit('open-settings')"
        >
          <img
            :src="'/app-icon.png'"
            alt=""
            aria-hidden="true"
            draggable="false"
            class="size-7 object-contain opacity-75 transition-opacity group-hover/brand:opacity-100 group-focus-visible/brand:opacity-100 dark:invert"
          />
        </button>
      </div>
      <div
        v-if="expanded"
        class="flex min-h-0 flex-col overflow-hidden border-t border-border-subtle"
      >
        <div
          id="sol-search-results"
          role="listbox"
          :aria-label="t('search.results')"
          class="min-h-0 overflow-hidden"
          :style="{ height: `${resultsHeight}px` }"
        >
          <ScrollArea class="sol-results-scroll h-full" type="auto" :vertical="resultsOverflow">
            <div class="p-2">
              <div
                v-if="status === 'loading'"
                class="flex h-24 items-center justify-center gap-2 text-sm text-muted-foreground"
              >
                <LoaderCircle
                  class="size-4 animate-spin text-muted-foreground"
                  aria-hidden="true"
                />
                {{ loadingLabel }}
              </div>

              <div
                v-else-if="status === 'error'"
                class="flex h-24 flex-col items-center justify-center gap-1 text-center"
              >
                <p class="text-sm font-medium text-foreground">{{ t("search.error") }}</p>
                <button
                  type="button"
                  class="mt-1 inline-flex items-center gap-1 rounded-md border border-border bg-card px-2.5 py-1 text-xs text-foreground shadow-[var(--shadow-xs)] hover:bg-hover-background focus-visible:bg-muted"
                  @click="retrySearch"
                >
                  <RefreshCw class="size-3.5" />
                  {{ t("search.retry") }}
                </button>
              </div>

              <div
                v-else-if="
                  status === 'ready' && capsuleItems.length > 0 && currentResults.length === 0
                "
                class="flex h-24 items-center justify-center text-center"
              >
                <p class="text-sm text-muted-foreground">{{ t("search.capsuleEmpty.title") }}</p>
              </div>

              <div
                v-else-if="showRecentEmpty"
                class="flex h-24 items-center justify-center text-center"
              >
                <p class="text-sm text-muted-foreground">{{ t("search.recentEmpty.title") }}</p>
              </div>

              <div
                v-else-if="status === 'ready' && currentResults.length === 0"
                class="flex h-24 items-center justify-center text-center"
              >
                <p class="text-sm text-muted-foreground">{{ t("search.empty.title") }}</p>
              </div>

              <AggregateResults
                v-else-if="aggregate"
                :groups="displayGroups"
                :selected-index="selectedIndex"
                :expanded-groups="expandedGroups"
                :columns="columns"
                :query="resultsQuery"
                :show-path="settings.showResultPath"
                @hover="select($event, true)"
                @execute="execute"
                @toggle-group="toggleGroup"
                @group-contextmenu="openGroupMenu"
                @result-contextmenu="openResultMenu"
              />

              <ListResults
                v-else
                :results="currentResults"
                :selected-index="selectedIndex"
                :show-path="settings.showResultPath"
                :executing-id="executingId"
                :query="resultsQuery"
                @result-contextmenu="openResultMenu"
                @hover="select($event, true)"
                @execute="execute"
              />
            </div>
          </ScrollArea>
        </div>
        <ActionBar v-if="showFooter && selectedResult" class="shrink-0">
          <template #left>
            <EntityIcon
              :kind="
                selectedResult.kind === 'app'
                  ? 'app'
                  : selectedResult.kind === 'command'
                    ? 'command'
                    : 'file'
              "
              :app-id="selectedResult.appId ?? undefined"
              :command-id="selectedResult.commandId ?? undefined"
              :src="selectedResult.iconUrl ?? undefined"
              :path="
                selectedResult.kind === 'file' || selectedResult.kind === 'directory'
                  ? selectedResult.target
                  : undefined
              "
              :size="15"
              alt=""
            />
            <span class="truncate text-[11.5px] font-medium text-foreground/80">
              {{ selectedResult.title }}
            </span>
            <span
              v-if="selectedResultDetail"
              class="min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground/80"
            >
              {{ selectedResultDetail }}
            </span>
          </template>
          <template #right>
            <span class="inline-flex items-center gap-1.5 text-[11.5px] text-foreground/85">
              <span>{{ resultActionLabel(selectedResult) }}</span>
              <Kbd size="xs">↵</Kbd>
            </span>
            <span class="h-3 w-px bg-border" aria-hidden="true" />
            <button
              type="button"
              class="inline-flex items-center gap-1.5 rounded px-1 py-0.5 text-[11.5px] text-muted-foreground transition-colors hover:bg-hover-background hover:text-foreground"
              @click="openResultMenu(selectedResult, $event)"
            >
              <span>{{ t("search.actions") }}</span>
              <Kbd size="xs">{{ t("search.rightClick") }}</Kbd>
            </button>
          </template>
        </ActionBar>
      </div>
    </section>

    <div
      v-if="contextMenu"
      data-context-menu
      role="menu"
      class="fixed z-50 w-48 rounded-[var(--card-radius)] border border-border bg-popover p-1 text-[13px] text-popover-foreground shadow-[var(--shadow-popover)]"
      :style="{ left: `${contextMenu.x}px`, top: `${contextMenu.y}px` }"
      @mousedown.stop
    >
      <button
        v-if="contextMenu.groupId"
        type="button"
        role="menuitem"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
        @click="
          toggleGroup(contextMenu.groupId);
          closeContextMenu();
        "
      >
        <ChevronDown
          v-if="expandedGroups.includes(contextMenu.groupId)"
          class="size-3.5 text-muted-foreground"
        />
        <ChevronRight v-else class="size-3.5 text-muted-foreground" />
        {{
          expandedGroups.includes(contextMenu.groupId)
            ? t("search.collapseGroup")
            : t("search.expandGroup")
        }}
      </button>
      <template v-else-if="contextMenu.result">
        <button
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
          @click="runMenuResult(contextMenu.result)"
        >
          <Play class="size-3.5 text-muted-foreground" />
          {{ resultActionLabel(contextMenu.result) }}
        </button>
        <button
          v-if="resultHasPath(contextMenu.result)"
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
          @click="revealMenuResult(contextMenu.result)"
        >
          <FolderSearch class="size-3.5 text-muted-foreground" />
          {{ t("search.revealResult") }}
        </button>
        <button
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
          @click="copyMenuResult(contextMenu.result)"
        >
          <Copy class="size-3.5 text-muted-foreground" />
          {{ contextMenu.result.kind === "command" ? t("search.copyName") : t("search.copyPath") }}
        </button>
        <div class="my-1 border-t border-border" />
        <button
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
          @click="removeUsageResult(contextMenu.result)"
        >
          <Trash2 class="size-3.5 text-muted-foreground" />
          {{ t("search.removeUsage") }}
        </button>
        <button
          v-if="aggregate"
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover-background focus-visible:bg-muted"
          @click="togglePinnedResult(contextMenu.result)"
        >
          <PinOff
            v-if="isPinnedResult(contextMenu.result.id)"
            class="size-3.5 text-muted-foreground"
          />
          <Pin v-else class="size-3.5 text-muted-foreground" />
          {{
            isPinnedResult(contextMenu.result.id) ? t("search.unpinResult") : t("search.pinResult")
          }}
        </button>
      </template>
    </div>

    <p class="sr-only" aria-live="polite">{{ liveMessage }}</p>
  </div>
</template>
