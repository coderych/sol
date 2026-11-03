<script setup lang="ts">
import { imageMimeType } from "@/lib/file-kind";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  FolderSearch,
  LoaderCircle,
  Pin,
  PinOff,
  Play,
  RefreshCw,
  Search,
  Settings,
  Trash2,
} from "@lucide/vue";
import type { Event, UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview, type DragDropEvent } from "@tauri-apps/api/webview";
import {
  DEFAULT_CONTENT_RULES,
  DEFAULT_SETTINGS,
  bestMatches,
  contentCandidates,
  groupResults,
  matchContentRules,
  pluginCommandDescriptors,
  pluginIdFromCommandId,
  pluginMatchCandidates,
  resolveTabCompletion,
  searchColumnar,
  type AppEntry,
  type AppIndexSnapshot,
  type CapsuleItem,
  type ClipboardSnapshot,
  type CommandDescriptor,
  type FileIndexSnapshot,
  type FileSearchHit,
  type InputCapsule,
  type InputPayload,
  type InstalledPluginInfo,
  type PluginCommandInfo,
  type SearchGroup,
  type SearchResult,
  type UsageRecord,
} from "@sol/core";
import { ScrollArea } from "@sol/ui";
import AggregateResults from "@/components/AggregateResults.vue";
import ClipboardCapsule from "@/components/ClipboardCapsule.vue";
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

const { t } = useI18n();
const store = useSettings();
const { snapshot, error: settingsError, ensureLoaded } = store;
const settings = computed(() => snapshot.value?.value ?? DEFAULT_SETTINGS);

type SearchStatus = "idle" | "loading" | "ready" | "error";

const query = ref("");
const resultsQuery = ref("");
const searchPending = ref(false);
const inputElement = ref<HTMLInputElement | null>(null);
const apps = ref<AppEntry[]>([]);
const indexing = ref(false);
const indexError = ref<string | null>(null);
const fileIndexing = ref(false);
const fileError = ref<string | null>(null);
const status = ref<SearchStatus>("idle");
const results = ref<SearchResult[]>([]);
const groups = ref<SearchGroup[]>([]);
const PINNED_RESULTS_KEY = "sol.pinned-results";
const pinnedResults = ref<SearchResult[]>(readPinnedResults());
interface ContextMenuState {
  x: number;
  y: number;
  groupId: string | null;
  result: SearchResult | null;
}
const contextMenu = ref<ContextMenuState | null>(null);

function readPinnedResults(): SearchResult[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(PINNED_RESULTS_KEY) ?? "[]");
    if (!Array.isArray(parsed)) {
      return [];
    }
    return parsed.filter(
      (item): item is SearchResult =>
        typeof item === "object" &&
        item !== null &&
        typeof (item as SearchResult).id === "string" &&
        typeof (item as SearchResult).title === "string" &&
        typeof (item as SearchResult).kind === "string",
    );
  } catch {
    return [];
  }
}

function persistPinnedResults(): void {
  localStorage.setItem(PINNED_RESULTS_KEY, JSON.stringify(pinnedResults.value));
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
const installedPlugins = shallowRef<InstalledPluginInfo[]>([]);

let requestSequence = 0;
let lastKeyboardNavAt = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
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
const columns = computed(() => aggregateColumns(panelWidth.value || WINDOW_WIDTH));
const displayGroups = computed<Array<{ id: string; results: SearchResult[] }>>(() => {
  if (resultsQuery.value.trim()) {
    if (!aggregate.value) return groups.value;
    const best = bestMatches(results.value);
    return best.length > 0 ? [{ id: "best", results: best }, ...groups.value] : groups.value;
  }
  const normal = groups.value.filter((group) => group.results.length > 0);
  const pinned = decorateResults(pinnedResults.value).map((result) => {
    if (result.kind !== "app") return result;
    const app =
      apps.value.find((entry) => entry.id === result.appId) ??
      apps.value.find((entry) => entry.target.toLowerCase() === result.target.toLowerCase());
    return { ...result, appId: app?.id ?? null };
  });
  return pinnedResults.value.length > 0 ? [...normal, { id: "pinned", results: pinned }] : normal;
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
    settings.value.showRecent ||
    (aggregate.value && pinnedResults.value.length > 0),
);

const commandDescriptors = computed<CommandDescriptor[]>(() => [
  ...hostCommandDescriptors(t),
  ...pluginCommandDescriptors(pluginCommands.value),
]);

const pluginCommands = computed<PluginCommandInfo[]>(() =>
  installedPlugins.value.filter((plugin) => plugin.enabled).flatMap((plugin) => plugin.commands),
);

const enabledPluginIds = computed(
  () =>
    new Set(installedPlugins.value.filter((plugin) => plugin.enabled).map((plugin) => plugin.id)),
);

function pluginIcon(pluginId: string | null): string | null {
  if (!pluginId) {
    return null;
  }
  return installedPlugins.value.find((plugin) => plugin.id === pluginId)?.iconUrl ?? null;
}

/** 停用插件的最近使用不再作为候选；每次搜索结果补齐插件真实图标。 */
function decorateResults(items: SearchResult[]): SearchResult[] {
  return items
    .filter((result) => !result.pluginId || enabledPluginIds.value.has(result.pluginId))
    .map((result) => {
      const plugin = installedPlugins.value.find((entry) => entry.id === result.pluginId);
      const command = plugin?.commands.find((entry) => entry.id === result.commandId);
      return {
        ...result,
        title: command?.name ?? result.title,
        iconUrl: pluginIcon(result.pluginId) ?? result.iconUrl,
        subtitle: result.pluginId ? (plugin?.name ?? result.subtitle) : result.subtitle,
      };
    });
}

const completionCandidates = computed(() =>
  commandDescriptors.value.flatMap((command) => [command.name, ...command.keywords]),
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
const contentText = computed(() => query.value.trim() || capsuleText.value);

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
const resultsMaxHeight = computed(() => (aggregate.value ? aggregateMaxHeight.value : 320));
const resultsHeight = computed(() => {
  if (status.value !== "ready") {
    return 112;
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
const loadingLabel = computed(() =>
  indexing.value && apps.value.length === 0 ? t("search.indexing") : t("search.loading"),
);
const aggregateMaxHeight = computed(() => {
  const available = window.screen?.availHeight ?? 0;
  return available > 240 ? Math.max(320, Math.round(available - 96)) : 420;
});
const selectedId = computed(() =>
  selectedIndex.value >= 0 ? `sol-result-${selectedIndex.value}` : undefined,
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

/** 窗口尺寸必须与可见面板一致，避免截图/命中区域出现透明外边。 */
function syncWindowSize(): void {
  const element = panel.value;
  if (!props.active || !element) {
    return;
  }
  const rect = element.getBoundingClientRect();
  if (rect.width > 0) {
    panelWidth.value = Math.ceil(rect.width);
  }
  const measured = Math.ceil(rect.height);
  const expected = 57 + (expanded.value ? resultsHeight.value : 0);
  const height = Math.max(measured, expected);
  if (height <= 0 || Math.abs(height - appliedHeight) < 1) {
    return;
  }
  appliedHeight = height;
  void host.windowSetSize(WINDOW_WIDTH, height).catch(() => undefined);
  void nextTick(measureScroll);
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

function focusInput(selectAll = true): void {
  void nextTick(() => {
    inputElement.value?.focus();
    if (selectAll) {
      inputElement.value?.select();
    }
  });
}

let indexRevision = -1;

function applyIndex(next: AppIndexSnapshot): void {
  if (next.revision < indexRevision) {
    return;
  }
  indexRevision = next.revision;
  apps.value = next.apps;
  indexing.value = next.indexing;
  indexError.value = next.error;
  scheduleSearch();
  if (!next.indexing && !next.error) {
    void loadUsage().then(scheduleSearch);
  }
}

function applyFiles(next: FileIndexSnapshot): void {
  fileIndexing.value = next.indexing;
  fileError.value = next.error;
  if (!next.indexing && !next.error) {
    void loadUsage().then(scheduleSearch);
  }
  if (query.value.trim().length > 0) {
    scheduleSearch();
  }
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
  try {
    applyFiles(rescan ? await host.filesRescan() : await host.filesState());
  } catch (cause) {
    fileError.value = asHostError(cause).message;
  }
}

async function loadUsage(): Promise<void> {
  try {
    usage.value = await host.usageList(80);
  } catch {
    usage.value = [];
  }
}

async function loadPlugins(): Promise<void> {
  try {
    installedPlugins.value = await host.pluginsList();
    scheduleSearch();
  } catch {
    installedPlugins.value = [];
  }
}

/** 只上传已规范化的事实，不把胶囊摘要当作插件业务参数。 */
function pluginMatchRequest(text: string) {
  const kinds = new Set<"text" | "image" | "files">();
  const files: Array<{ kind: "file" | "folder"; name: string }> = [];
  let image: { mimeType: string; width: number; height: number } | undefined;
  let capsuleText: string | undefined;
  if (text.length > 0) kinds.add("text");
  for (const item of capsuleItems.value) {
    if (item.kind === "text") {
      kinds.add("text");
      capsuleText = `${capsuleText ?? ""}${capsuleText ? "\n" : ""}${item.text}`;
    } else if (item.kind === "image") {
      kinds.add("image");
      image = {
        mimeType: imageMimeType(item.path),
        width: item.width,
        height: item.height,
      };
    } else {
      kinds.add("files");
      for (const [index, path] of item.paths.entries()) {
        const name = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
        files.push({
          kind: item.kinds?.[index] ?? (/\.([a-z0-9]{1,8})$/i.test(name) ? "file" : "folder"),
          name,
        });
      }
    }
  }
  return {
    query: text,
    inputKinds: [...kinds],
    hasInput: capsuleItems.value.length > 0,
    text: capsuleText ?? text,
    image,
    files,
  };
}

function pluginInputPayload(): InputPayload | undefined {
  const files = capsuleItems.value.find((item) => item.kind === "files");
  if (files && files.kind === "files") {
    return {
      kind: "paths",
      items: files.paths.map((path, index) => {
        const name = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
        return {
          kind:
            files.kinds?.[index] ??
            (/\.([a-z0-9]{1,8})$/i.test(name) ? ("file" as const) : ("folder" as const)),
          pathToken: files.tokens[index] ?? "",
          name,
          displayPath: path,
          availability: "available" as const,
        };
      }),
    };
  }
  const text = capsuleItems.value.find((item) => item.kind === "text");
  if (text && text.kind === "text") {
    return {
      kind: "text",
      text: text.text,
      html: text.html ?? undefined,
      rtf: text.rtf ?? undefined,
    };
  }
  const image = capsuleItems.value.find((item) => item.kind === "image");
  if (image?.kind === "image") {
    return {
      kind: "image",
      assetId: image.id,
      mimeType: imageMimeType(image.path),
      width: image.width,
      height: image.height,
    };
  }
  return undefined;
}

function resetQuery(): void {
  clearTimeout(searchTimer);
  requestSequence += 1;
  contentHeight.value = 0;
  query.value = "";
  resultsQuery.value = "";
  searchPending.value = false;
  results.value = [];
  groups.value = [];
  recentOnly.value = false;
  selectedIndex.value = -1;

  actionError.value = null;
  status.value = "idle";
}

function applyOutcome(outcome: ReturnType<typeof searchColumnar>, text: string): void {
  contentHeight.value = 0;
  const decorated = decorateResults(outcome.results);
  resultsQuery.value = text;
  results.value = decorated;
  groups.value = groupResults(decorated);
  recentOnly.value = outcome.recentOnly;
  status.value = "ready";
  selectedIndex.value = currentResults.value.length > 0 ? 0 : -1;
}

async function runSearch(text: string, requestId: number): Promise<void> {
  let files: FileSearchHit[] = [];
  const pluginMatches = host.pluginsMatch(pluginMatchRequest(text)).catch(() => []);
  if (text.length > 0 && settings.value.fileSearchEnabled) {
    try {
      files = await host.filesSearch(text, settings.value.maxResults * 2);
    } catch (cause) {
      fileError.value = asHostError(cause).message;
    }
  }
  const pluginHits = await pluginMatches;
  if (requestId !== requestSequence) {
    return;
  }

  const matches = matchContentRules(DEFAULT_CONTENT_RULES, contentText.value, capsule.value);
  const extraCommands = [
    ...contentCandidates(matches, commandDescriptors.value),
    ...pluginMatchCandidates(pluginCommands.value, pluginHits),
  ];
  const usableUsage = usage.value.filter((record) => {
    const pluginId = pluginIdFromCommandId(record.target);
    return !pluginId || enabledPluginIds.value.has(pluginId);
  });
  const outcome = searchColumnar({
    query: text,
    apps: apps.value,
    files,
    commands: commandDescriptors.value,
    extraCommands,
    usage: usableUsage,
    capsule: capsule.value,
    limit: settings.value.maxResults,
    requestId,
  });
  if (requestId !== requestSequence) {
    return;
  }
  searchPending.value = false;
  applyOutcome(outcome, text);
}

function scheduleSearch(): void {
  clearTimeout(searchTimer);
  const text = query.value.trim();
  const requestId = ++requestSequence;

  if (text.length === 0 && capsuleItems.value.length === 0) {
    searchPending.value = false;

    if (!settings.value.showRecent && (!aggregate.value || pinnedResults.value.length === 0)) {
      resultsQuery.value = "";
      results.value = [];
      groups.value = [];
      recentOnly.value = false;
      selectedIndex.value = -1;
      status.value = "idle";
      return;
    }
    const outcome = searchColumnar({
      query: "",
      apps: apps.value,
      files: [],
      commands: [],
      usage: settings.value.showRecent ? usage.value : [],
      capsule: capsule.value,
      limit: settings.value.maxResults,
      requestId,
    });
    applyOutcome(outcome, "");
    return;
  }

  if (indexError.value && apps.value.length === 0) {
    status.value = "error";

    return;
  }
  if (indexing.value && apps.value.length === 0) {
    status.value = "loading";
  }
  searchPending.value = true;
  searchTimer = setTimeout(() => {
    if (requestId !== requestSequence) {
      return;
    }
    void runSearch(text, requestId);
  }, 120);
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
    focusInput(false);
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

function togglePinnedResult(result: SearchResult): void {
  pinnedResults.value = isPinnedResult(result.id)
    ? pinnedResults.value.filter((item) => item.id !== result.id)
    : [...pinnedResults.value, result];
  persistPinnedResults();
  closeContextMenu();
  void nextTick(() => {
    const index = currentResults.value.findIndex((item) => item.id === result.id);
    if (index >= 0) {
      select(index);
    } else if (selectedIndex.value >= currentResults.value.length) {
      selectedIndex.value = currentResults.value.length - 1;
    }
    syncWindowSize();
  });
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
  focusInput(false);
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
  focusInput(false);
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
    focusInput(false);
    return;
  }
  clearTimer = setTimeout(() => {
    if (props.active && query.value.trim().length > 0) {
      resetQuery();
      focusInput(false);
    }
  }, remaining);
}

function handleHidden(): void {
  clearClearTimer();
  if (settings.value.clearSearchIdle === "immediate" && query.value.trim().length > 0) {
    resetQuery();
  }
}

async function handleShown(): Promise<void> {
  if (!props.active) {
    return;
  }
  const policy = settings.value.clearSearchIdle;
  if (policy === "onShow" || policy === "immediate") {
    resetQuery();
  }
  focusInput();
  await loadUsage();
  scheduleSearch();
  await maybeAutoPaste();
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
    focusInput(false);
  }
}

function commandQuery(result: SearchResult): string | undefined {
  if (result.commandId === "sol:open-url" || result.commandId === "sol:copy-text") {
    return contentText.value;
  }
  if (result.commandId === "sol:reveal-path") {
    return query.value.trim() || contentText.value;
  }
  return undefined;
}

function hideAfterCommand(id: string): boolean {
  return ["sol:open-url", "sol:copy-text", "sol:reveal-path"].includes(id);
}

async function execute(index: number): Promise<void> {
  if (searchPending.value || status.value !== "ready") {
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
  try {
    if (result.pluginId) {
      const run = await host.pluginsRun({
        commandId: result.commandId!,
        query: contentText.value,
        input: pluginInputPayload(),
        trigger: "launcher",
      });
      if (run.type === "script") {
        if (settings.value.clearQueryAfterLaunch) {
          resetQuery();
          clearCapsule();
        }
        await loadUsage();
        scheduleSearch();
        if (run.afterSuccess === "hide") {
          await host.windowHide();
        } else if (props.active) {
          focusInput(false);
        }
      } else if (settings.value.clearQueryAfterLaunch) {
        resetQuery();
        clearCapsule();
      }
      return;
    }
    if (result.kind === "app") {
      await host.appsLaunch(result.appId!);
    } else if (result.kind === "file" || result.kind === "directory") {
      await host.filesOpen(result.target);
    } else {
      await host.commandsRun(result.commandId!, commandQuery(result), result.title);
    }
    if (
      settings.value.clearQueryAfterLaunch &&
      (result.kind === "app" || result.kind === "file" || result.kind === "directory")
    ) {
      resetQuery();
      clearCapsule();
    }
    await loadUsage();
    if (
      result.kind === "app" ||
      result.kind === "file" ||
      result.kind === "directory" ||
      (result.commandId !== null && hideAfterCommand(result.commandId))
    ) {
      await host.windowHide();
    } else if (
      result.kind === "command" &&
      result.commandId !== "sol:settings" &&
      result.commandId !== "sol:quit"
    ) {
      focusInput(false);
    }
  } catch (cause) {
    const issue = asHostError(cause);
    const key = result.kind === "command" ? "search.commandFailed" : "search.launchFailed";
    actionError.value = t(key, { message: issue.detail ?? issue.message });
    if (result.kind === "app" || result.kind === "file" || result.kind === "directory") {
      await loadUsage();
      scheduleSearch();
    }
    focusInput(false);
  } finally {
    executingId.value = null;
  }
}

async function executeCommandId(commandId: string): Promise<void> {
  const index = currentResults.value.findIndex(
    (item) => item.commandId === commandId && item.kind === "command",
  );
  if (index >= 0) {
    await execute(index);
    return;
  }
  try {
    if (pluginIdFromCommandId(commandId)) {
      const run = await host.pluginsRun({
        commandId,
        query: contentText.value,
        input: pluginInputPayload(),
        trigger: "shortcut",
      });
      await loadUsage();
      if (run.type === "script" && run.afterSuccess === "hide") {
        await host.windowHide();
      }
      return;
    }
    const descriptor = commandDescriptors.value.find((command) => command.id === commandId);
    await host.commandsRun(commandId, undefined, descriptor?.name);
    await loadUsage();
  } catch (cause) {
    actionError.value = asHostError(cause).message;
  }
}

async function toggleDisplayMode(): Promise<void> {
  if (!snapshot.value) {
    return;
  }
  const next = settings.value.displayMode === "aggregate" ? "list" : "aggregate";
  try {
    await store.save({ ...settings.value, displayMode: next }, snapshot.value.revision);
    liveMessage.value = t("search.modeChanged", { mode: t(`mode.${next}`) });
  } catch (cause) {
    actionError.value = asHostError(cause).message;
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
  void host.windowHide();
}

function completeQuery(): void {
  const completion = resolveTabCompletion(query.value, completionCandidates.value);
  if (completion) {
    query.value = completion;
    focusInput(false);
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
  const action = resolveSearchKey(event, composing.value);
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
      if (expanded.value && status.value === "ready" && selectedIndex.value >= 0) {
        event.preventDefault();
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
      focusInput(false);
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
  scheduleSearch();
  armClearTimer();
});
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
watch([expanded, resultsHeight, columns], () => {
  void nextTick(syncWindowSize);
});
watch([status, results, groups, expandedGroups, columns, aggregate], () => {
  contentHeight.value = 0;
  void nextTick(measureScroll);
});
watch(
  () => settings.value.maxResults,
  () => scheduleSearch(),
);
watch(
  () => settings.value.showRecent,
  () => scheduleSearch(),
);
watch(
  () => settings.value.commandPreferences,
  () => void loadPlugins(),
  { deep: true },
);
watch(
  () => props.active,
  (active) => {
    if (active) {
      appliedHeight = 0;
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
      clearClearTimer();
      appliedHeight = 0;
    }
  },
);

onMounted(async () => {
  document.addEventListener("keydown", onKeydown, true);
  document.addEventListener("mousedown", handleDocumentPointer);
  await ensureLoaded();
  await loadUsage();
  await loadPlugins();
  unlisteners.push(await listenHost<AppIndexSnapshot>("apps:indexed", applyIndex));
  unlisteners.push(await listenHost("files:indexed", () => void loadFiles()));
  unlisteners.push(await listenHost("plugins:changed", () => void loadPlugins()));
  unlisteners.push(
    await listenHost<{ error?: { message: string } }>("plugin:view-failed", (payload) => {
      actionError.value = payload.error?.message ?? t("search.commandFailed", { message: "" });
    }),
  );
  unlisteners.push(
    await listenHost<string>("plugin:view-closed", () => {
      void loadUsage().then(scheduleSearch);
      void nextTick(() => focusInput(false));
    }),
  );
  unlisteners.push(
    await listenHost<string | null>("quick:run-command", (id) => {
      if (id) {
        void executeCommandId(id);
      }
    }),
  );
  unlisteners.push(
    await listenHost<string>("quick:search", (text) => {
      query.value = text;
      focusInput();
    }),
  );
  unlisteners.push(await listenHost("quick:toggle-display", () => void toggleDisplayMode()));
  unlisteners.push(
    await listenHost<string>("quick:failed", (message) => {
      actionError.value = message;
    }),
  );
  unlisteners.push(await listenHost("window:shown", () => void handleShown()));
  unlisteners.push(await listenHost("window:hidden", handleHidden));
  unlisteners.push(await listenHost<number>("clipboard:cleared", handleClipboardCleared));
  unlisteners.push(await getCurrentWebview().onDragDropEvent(handleDragDrop));
  await Promise.all([loadIndex(), loadFiles()]);
  scheduleSearch();
  await nextTick();
  observePanel();
  if (props.active) {
    await handleShown();
  }
});

onBeforeUnmount(() => {
  document.removeEventListener("keydown", onKeydown, true);
  document.removeEventListener("mousedown", handleDocumentPointer);
  clearTimeout(searchTimer);
  clearClearTimer();
  panelObserver?.disconnect();
  for (const unlisten of unlisteners) {
    unlisten();
  }
});
</script>

<template>
  <div class="flex h-full w-full items-start justify-center" data-tauri-drag-region>
    <section
      ref="panel"
      class="sol-surface w-full overflow-hidden"
      :class="[
        expanded || capsuleItems.length > 0 ? 'rounded-[14px]' : 'rounded-[28px]',
        settings.animationsEnabled ? 'transition-[border-radius] duration-150' : 'transition-none',
      ]"
    >
      <div class="flex h-14 items-center gap-3 pl-5 pr-4" data-tauri-drag-region="deep">
        <Search class="size-5 shrink-0 text-muted-foreground" aria-hidden="true" />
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
          class="sol-result-text h-full min-w-[96px] flex-1 bg-transparent text-foreground outline-none placeholder:text-muted-foreground"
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
          @compositionstart="composing = true"
          @compositionend="composing = false"
        />
        <span
          v-if="settings.showHotkeyHint && !expanded && !capsuleItems.length"
          class="hidden shrink-0 rounded-md border-[0.5px] border-border px-1.5 py-0.5 text-[11px] text-muted-foreground sm:inline"
        >
          {{ settings.hotkey }}
        </span>
        <LoaderCircle
          v-if="status === 'loading'"
          class="size-4 shrink-0 animate-spin text-muted-foreground"
          aria-hidden="true"
        />
        <button
          type="button"
          class="sol-icon-button size-8 shrink-0 rounded-full"
          :aria-label="t('search.openSettings')"
          :title="t('search.openSettings')"
          @click="emit('open-settings')"
        >
          <Settings class="size-4" />
        </button>
      </div>
      <div v-if="expanded" class="border-t-[0.5px] border-border">
        <div
          id="sol-search-results"
          role="listbox"
          :aria-label="t('search.results')"
          class="overflow-hidden"
          :style="{ height: `${resultsHeight}px` }"
        >
          <ScrollArea class="sol-results-scroll h-full" type="auto">
            <div class="p-2">
              <div
                v-if="status === 'loading'"
                class="flex h-24 items-center justify-center gap-2 text-sm text-muted-foreground"
              >
                <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
                {{ loadingLabel }}
              </div>

              <div
                v-else-if="status === 'error'"
                class="flex h-24 flex-col items-center justify-center gap-1 text-center"
              >
                <p class="text-sm text-foreground">{{ t("search.error") }}</p>
                <button
                  type="button"
                  class="mt-1 inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs text-foreground hover:bg-muted/60 focus-visible:bg-muted/60"
                  @click="loadIndex(true)"
                >
                  <RefreshCw class="size-3.5" />
                  {{ t("search.retry") }}
                </button>
              </div>

              <div
                v-else-if="status === 'idle' && capsuleItems.length > 0"
                class="flex h-24 flex-col items-center justify-center gap-1 text-center"
              >
                <p class="text-sm text-foreground">{{ t("search.capsuleEmpty.title") }}</p>
                <p class="text-xs text-muted-foreground">{{ t("search.capsuleEmpty.hint") }}</p>
              </div>

              <div
                v-else-if="showRecentEmpty"
                class="flex h-24 flex-col items-center justify-center gap-1 text-center"
              >
                <p class="text-sm text-foreground">{{ t("search.recentEmpty.title") }}</p>
                <p class="text-xs text-muted-foreground">{{ t("search.recentEmpty.hint") }}</p>
              </div>

              <div
                v-else-if="status === 'ready' && currentResults.length === 0"
                class="flex h-24 flex-col items-center justify-center gap-1 text-center"
              >
                <p class="text-sm text-foreground">{{ t("search.empty.title") }}</p>
                <p class="text-xs text-muted-foreground">{{ t("search.empty.hint") }}</p>
              </div>

              <AggregateResults
                v-else-if="aggregate"
                :groups="displayGroups"
                :selected-index="selectedIndex"
                :expanded-groups="expandedGroups"
                :columns="columns"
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
      </div>
    </section>

    <div
      v-if="contextMenu"
      data-context-menu
      role="menu"
      class="fixed z-50 w-44 rounded-lg border border-border bg-card p-1 text-sm"
      :style="{ left: `${contextMenu.x}px`, top: `${contextMenu.y}px` }"
      @mousedown.stop
    >
      <button
        v-if="contextMenu.groupId"
        type="button"
        role="menuitem"
        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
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
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
          @click="runMenuResult(contextMenu.result)"
        >
          <Play class="size-3.5 text-muted-foreground" />
          {{ resultActionLabel(contextMenu.result) }}
        </button>
        <button
          v-if="resultHasPath(contextMenu.result)"
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
          @click="revealMenuResult(contextMenu.result)"
        >
          <FolderSearch class="size-3.5 text-muted-foreground" />
          {{ t("search.revealResult") }}
        </button>
        <button
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
          @click="copyMenuResult(contextMenu.result)"
        >
          <Copy class="size-3.5 text-muted-foreground" />
          {{ contextMenu.result.kind === "command" ? t("search.copyName") : t("search.copyPath") }}
        </button>
        <div class="my-1 border-t border-border" />
        <button
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
          @click="removeUsageResult(contextMenu.result)"
        >
          <Trash2 class="size-3.5 text-muted-foreground" />
          {{ t("search.removeUsage") }}
        </button>
        <button
          v-if="aggregate"
          type="button"
          role="menuitem"
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-muted/60 focus-visible:bg-muted/60"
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
