<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  sol,
  type ClipboardHistoryItem,
  type HistoryQuery,
  type IconRequest,
  type InvocationContext,
  type PathItem,
} from "@sol/sdk";
import { Button, EmptyState, ScrollArea } from "@sol/ui";
import {
  PhArrowSquareOut,
  PhCircleNotch,
  PhClipboard,
  PhClipboardText,
  PhDownloadSimple,
  PhFile,
  PhFolder,
  PhFolderMinus,
  PhImage,
  PhMagicWand,
  PhPlus,
  PhStar,
  PhTextAa,
  PhTrash,
  PhX,
} from "@phosphor-icons/vue";
import TimePickerPopover from "./components/TimePickerPopover.vue";
import {
  addItemToCustomTab,
  createCustomTab,
  deleteCustomTab,
  loadCustomTabs,
  loadCustomTabItems,
  removeItemFromCustomTab,
  saveCustomTabs,
  type CustomTab,
} from "./lib/customTabs";
import { analyzeText, formatLabel } from "./lib/beautify";
import {
  formatAgo,
  formatBytes,
  formatStamp,
  historyAssetIds,
  historyQuery,
  iconKeyForName,
  imageExportName,
  imagePathsOf,
  imageTypeName,
  kindLabel,
  kindOf,
  matchesKind,
  matchesPinned,
  matchesTimeFilter,
  nextSelectionIndex,
  normalizeLimit,
  pasteFeedback,
  requestLimit,
  shouldHideAfterPaste,
  summaryText,
  type HistoryFilter,
  type TimeFilter,
  type TimeRange,
} from "./lib/history";

const filterChips: { id: HistoryFilter; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "text", label: "文本" },
  { id: "image", label: "图片" },
  { id: "file", label: "文件" },
  { id: "folder", label: "目录" },
];

const platformInfo =
  typeof navigator !== "undefined" ? `${navigator.platform} ${navigator.userAgent}` : "";
const revealLabel = /mac/i.test(platformInfo)
  ? "在访达中显示"
  : /win/i.test(platformInfo)
    ? "在资源管理器中显示"
    : "在文件管理器中显示";

const items = ref<ClipboardHistoryItem[]>([]);
const context = ref<InvocationContext | null>(null);
const search = ref("");
const filter = ref<HistoryFilter>("all");
const customTabs = ref<CustomTab[]>([]);
const activeCustomTabId = ref<string | null>(null);
const addingTab = ref(false);
const newTabName = ref("");
const newTabInput = ref<HTMLInputElement | null>(null);
const deleteDialogOpen = ref(false);
const customTabStripRef = ref<HTMLElement | null>(null);
const customTabMask = ref<"" | "sol-tab-mask-left" | "sol-tab-mask-right" | "sol-tab-mask-both">(
  "",
);
let customTabResizeObserver: ResizeObserver | undefined;
const draggingItemId = ref<string | null>(null);
const dragOverTabId = ref<string | null>(null);
const dragOverTrash = ref(false);
const dragGhostPos = ref<{ x: number; y: number }>({ x: 0, y: 0 });
const dragGhostLabel = ref("");
let pointerDrag: {
  item: ClipboardHistoryItem;
  startX: number;
  startY: number;
  active: boolean;
} | null = null;
let suppressNextClick = false;
const timeFilter = ref<TimeFilter>("all");
const customTimeRange = ref<TimeRange>({});
const pinnedOnly = ref(false);
const limit = ref(60);
const nextCursor = ref<string | undefined>();
const loading = ref(false);
const loadingMore = ref(false);
const pastingId = ref<string | null>(null);
const actionBusy = ref<string | null>(null);
const selectedId = ref<string | null>(null);
const imageUrls = ref<Record<string, string>>({});
const detailImageUrls = ref<Record<string, string>>({});
const failedDetailImages = ref<Record<string, boolean>>({});
const iconUrls = ref<Record<string, string>>({});
const failedImages = ref<Record<string, string>>({});
const now = ref(Date.now());
const beautifyEnabled = ref(true);
const listEl = ref<HTMLElement | null>(null);
const proxy = ref<HTMLInputElement | null>(null);
const loadMoreSentinel = ref<HTMLElement | null>(null);
let loadMoreObserver: IntersectionObserver | undefined;

const FOLDER_ICON_KEY = "system:folder";
const ICON_CONCURRENCY = 4;
const leases = new Map<string, { assetId: string; release: () => void }>();
const detailLeases = new Map<string, () => void>();
let detailRevision = 0;
const iconLeases = new Map<string, { assetId: string; release: () => void }>();
const historyAssets = new Set<string>();
const pendingImages = new Set<string>();
const pendingIcons = new Set<string>();
const pageCache = new Map<string, { items: ClipboardHistoryItem[]; nextCursor?: string }>();
const CACHE_LIMIT = 6;
let wantedIconKeys = new Set<string>();
let disposed = false;
let requestToken = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let skipDebounce = false;
let historyDirty = false;
let historyRevision = 0;
let historyViewport: HTMLElement | null = null;
const FIRST_PAGE_OFFSET = 24;

const activeCustomTab = computed(
  () => customTabs.value.find((tab) => tab.id === activeCustomTabId.value) ?? null,
);
const hasFilters = computed(
  () =>
    filter.value !== "all" ||
    activeCustomTabId.value !== null ||
    timeFilter.value !== "all" ||
    pinnedOnly.value ||
    search.value.trim().length > 0,
);
const filteredItems = computed(() => {
  let list = items.value.filter(
    (item) => matchesKind(item, filter.value) && matchesPinned(item, pinnedOnly.value),
  );
  if (activeCustomTab.value) {
    const allowed = new Set(activeCustomTab.value.itemIds);
    list = list.filter((item) => allowed.has(item.id));
    const query = search.value.trim().toLowerCase();
    if (query)
      list = list.filter((item) =>
        `${item.preview}\n${item.content.primary.kind === "text" ? item.content.primary.text : ""}`
          .toLowerCase()
          .includes(query),
      );
  }
  if (timeFilter.value !== "all") {
    list = list.filter((item) =>
      matchesTimeFilter(item, timeFilter.value, now.value, customTimeRange.value),
    );
  }
  return list;
});
const canAct = computed(() => context.value !== null);
const previewItem = computed(
  () => filteredItems.value.find((item) => item.id === selectedId.value) ?? null,
);
const previewTitle = computed(() => {
  const item = previewItem.value;
  if (!item) return "";
  const primary = item.content.primary;
  if (imagePathsOf(item).length) return summaryText(item);
  if (primary.kind === "image" && primary.name) return primary.name;
  return kindLabel(kindOf(item));
});
const previewPaths = computed(() => {
  const item = previewItem.value;
  return item ? pathsOf(item) : [];
});
const previewRevealPath = computed(() => {
  const item = previewItem.value;
  if (!item) return null;
  return pathsOf(item).find((path) => path.availability === "available") ?? null;
});
const previewValues = computed<string[]>(() => {
  const item = previewItem.value;
  if (!item) return [];
  const primary = item.content.primary;
  if (primary.kind === "image") {
    if (imagePathsOf(item).length) return [];
    return [
      primary.mimeType.replace(/^image\//, "").toUpperCase(),
      primary.width > 0 && primary.height > 0 ? `${primary.width} × ${primary.height}` : "",
      formatBytes(primary.byteSize ?? 0),
    ].filter(Boolean);
  }
  if (primary.kind === "text") {
    return [`${Array.from(primary.text || item.preview).length} 字符`];
  }
  if (primary.kind !== "paths") return [];
  const bytes = primary.items.reduce((sum, path) => sum + (path.byteSize ?? 0), 0);
  const referencesOriginal = primary.items.some(
    (path) => path.kind === "file" && path.availability === "available" && !path.snapshotAssetId,
  );
  return [
    `${primary.items.length} 个项目`,
    bytes > 0 ? formatBytes(bytes) : "",
    referencesOriginal ? "引用原文件" : "",
  ].filter(Boolean);
});
const previewSnapshotLabel = computed(() => {
  const state = previewItem.value?.snapshotState;
  if (state === "failed" || state === "partial")
    return (
      previewItem.value?.snapshotError?.message || (state === "failed" ? "保存失败" : "部分保存")
    );
  if (state === "saving") return "保存中";
  return "";
});
const BEAUTIFY_LIMIT = 1_000_000;
const analyzedPreview = computed(() => {
  const item = previewItem.value;
  if (!item || item.content.primary.kind !== "text") return null;
  const text = textOf(item);
  if (text.length > BEAUTIFY_LIMIT) return null;
  return analyzeText(text);
});
const detectedFormat = computed(() => analyzedPreview.value?.format ?? null);
const detectedFormatLabel = computed(() =>
  detectedFormat.value ? formatLabel(detectedFormat.value) : "",
);
const beautified = computed(() =>
  beautifyEnabled.value ? (analyzedPreview.value?.beautified ?? null) : null,
);
function selectItem(item: ClipboardHistoryItem): void {
  if (suppressNextClick) return;
  selectedId.value = item.id;
}
function selectBuiltInFilter(id: HistoryFilter): void {
  activeCustomTabId.value = null;
  filter.value = id;
}

function selectCustomTab(tabId: string): void {
  activeCustomTabId.value = tabId;
  if (filter.value !== "all") {
    filter.value = "all";
  }
}

function startAddTab(): void {
  addingTab.value = true;
  newTabName.value = "";
  void nextTick(() => {
    const el = customTabStripRef.value;
    if (el) el.scrollLeft = el.scrollWidth;
    updateCustomTabsMask();
    newTabInput.value?.focus();
  });
}

function updateCustomTabsMask(): void {
  const el = customTabStripRef.value;
  if (!el) {
    customTabMask.value = "";
    return;
  }
  const canLeft = el.scrollLeft > 4;
  const canRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 4;
  if (canLeft && canRight) customTabMask.value = "sol-tab-mask-both";
  else if (canRight) customTabMask.value = "sol-tab-mask-right";
  else if (canLeft) customTabMask.value = "sol-tab-mask-left";
  else customTabMask.value = "";
}

function onCustomTabsWheel(event: WheelEvent): void {
  const el = customTabStripRef.value;
  if (!el || el.scrollWidth <= el.clientWidth) return;
  if (Math.abs(event.deltaY) > Math.abs(event.deltaX)) {
    event.preventDefault();
    el.scrollLeft += event.deltaY;
    updateCustomTabsMask();
  }
}

function persistCustomTabs(tabs: CustomTab[]): void {
  void saveCustomTabs(tabs).catch((cause) => {
    notify(`保存分组失败：${messageOf(cause)}`);
  });
}

function confirmAddTab(): void {
  if (!addingTab.value) return;
  const { tabs, created } = createCustomTab(customTabs.value, newTabName.value);
  addingTab.value = false;
  newTabName.value = "";
  if (created) {
    customTabs.value = tabs;
    persistCustomTabs(tabs);
    selectCustomTab(created.id);
    void nextTick(() => {
      const el = customTabStripRef.value;
      if (el) el.scrollLeft = el.scrollWidth;
      updateCustomTabsMask();
    });
  }
}

function cancelAddTab(): void {
  addingTab.value = false;
  newTabName.value = "";
  focusProxy();
}

async function requestDeleteCustomTab(tab: CustomTab): Promise<void> {
  if (deleteDialogOpen.value) return;
  deleteDialogOpen.value = true;
  let confirmed = false;
  try {
    confirmed = await sol.ui
      .confirm({
        title: `删除分组「${tab.name}」？`,
        message: "删除分组只会移除该自定义分类，不会删除剪贴板历史记录本身。",
        tone: "destructive",
        confirmLabel: "删除",
        cancelLabel: "取消",
      })
      .catch(() => false);
  } finally {
    deleteDialogOpen.value = false;
  }
  if (confirmed) {
    removeCustomTabById(tab.id);
  }
  focusProxy();
}

function removeCustomTabById(tabId: string): void {
  const next = deleteCustomTab(customTabs.value, tabId);
  customTabs.value = next;
  persistCustomTabs(next);
  if (activeCustomTabId.value === tabId) {
    activeCustomTabId.value = null;
  }
}

function removeFromActiveCustomTab(item: ClipboardHistoryItem): void {
  if (!activeCustomTabId.value) return;
  const next = removeItemFromCustomTab(customTabs.value, activeCustomTabId.value, item.id);
  customTabs.value = next;
  persistCustomTabs(next);
  ensureSelection();
}

function onItemPointerDown(item: ClipboardHistoryItem, event: PointerEvent): void {
  if (
    event.button !== 0 ||
    !canAct.value ||
    pastingId.value !== null ||
    actionBusy.value !== null
  ) {
    return;
  }
  pointerDrag = {
    item,
    startX: event.clientX,
    startY: event.clientY,
    active: false,
  };
}

function onWindowPointerMove(event: PointerEvent): void {
  if (!pointerDrag) return;
  if (!pointerDrag.active) {
    if (Math.hypot(event.clientX - pointerDrag.startX, event.clientY - pointerDrag.startY) < 6) {
      return;
    }
    pointerDrag.active = true;
    draggingItemId.value = pointerDrag.item.id;
    dragGhostLabel.value = labelOf(pointerDrag.item);
  }
  dragGhostPos.value = { x: event.clientX, y: event.clientY };
  const target = document.elementFromPoint(event.clientX, event.clientY) as HTMLElement | null;
  dragOverTrash.value = Boolean(target?.closest("[data-clipboard-trash]"));
  const tabEl = target?.closest<HTMLElement>("[data-custom-tab-id]");
  dragOverTabId.value = dragOverTrash.value ? null : (tabEl?.dataset.customTabId ?? null);
}

function onWindowPointerUp(event: PointerEvent): void {
  if (!pointerDrag) return;
  const wasActive = pointerDrag.active;
  const itemId = pointerDrag.item.id;
  const targetTabId = dragOverTabId.value;
  const remove = dragOverTrash.value;
  const cancelled = event.type === "pointercancel";
  pointerDrag = null;
  draggingItemId.value = null;
  dragOverTabId.value = null;
  dragOverTrash.value = false;
  dragGhostLabel.value = "";
  if (wasActive && !cancelled) {
    suppressNextClick = true;
    setTimeout(() => {
      suppressNextClick = false;
    }, 60);
    if (remove) {
      const item = items.value.find((entry) => entry.id === itemId);
      if (item) void removeItem(item);
    } else if (targetTabId) {
      const next = addItemToCustomTab(customTabs.value, targetTabId, itemId);
      customTabs.value = next;
      persistCustomTabs(next);
    }
  }
}

function focusProxy(): void {
  if (addingTab.value || deleteDialogOpen.value) return;
  applySubInput(search.value, true);
  proxy.value?.focus();
}

function onRootClick(event: MouseEvent): void {
  const target = event.target instanceof HTMLElement ? event.target : null;
  if (target?.closest("ul[data-history-list]")) return;
  focusProxy();
}

function onMarkdownClick(event: MouseEvent): void {
  const target = event.target instanceof HTMLElement ? event.target : null;
  const anchor = target?.closest("a[href]");
  if (!anchor) return;
  const href = anchor.getAttribute("href")?.trim() ?? "";
  if (!href) return;
  event.preventDefault();
  if (/^(?:https?:|mailto:)/i.test(href)) {
    void sol.system.openUrl(href, callOptions() ?? undefined).catch(() => {});
  }
}

function scrollCustomTabIntoView(tabId: string): void {
  void nextTick(() => {
    const strip = customTabStripRef.value;
    if (!strip) return;
    const selector = `[data-custom-tab-id="${CSS.escape(tabId)}"]`;
    strip.querySelector<HTMLElement>(selector)?.scrollIntoView({
      block: "nearest",
      inline: "nearest",
    });
    updateCustomTabsMask();
  });
}

function cycleFilter(delta: number): void {
  const entries: ({ kind: "builtin"; id: HistoryFilter } | { kind: "custom"; id: string })[] = [
    ...filterChips.map((chip) => ({ kind: "builtin" as const, id: chip.id })),
    ...customTabs.value.map((tab) => ({ kind: "custom" as const, id: tab.id })),
  ];
  if (!entries.length) return;
  const currentIndex =
    activeCustomTabId.value !== null
      ? entries.findIndex(
          (entry) => entry.kind === "custom" && entry.id === activeCustomTabId.value,
        )
      : entries.findIndex((entry) => entry.kind === "builtin" && entry.id === filter.value);
  const baseIndex = currentIndex >= 0 ? currentIndex : 0;
  const next = entries[(baseIndex + delta + entries.length) % entries.length]!;
  if (next.kind === "builtin") {
    selectBuiltInFilter(next.id);
  } else {
    selectCustomTab(next.id);
    scrollCustomTabIntoView(next.id);
  }
}
function onProxyInput(event: Event): void {
  search.value = (event.target as HTMLInputElement).value;
  applySubInput(search.value);
}
function onProxyKeydown(event: KeyboardEvent): void {
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === "ArrowUp") {
    event.preventDefault();
    moveSelection(-1);
    return;
  }
  if (event.key === "ArrowDown") {
    event.preventDefault();
    moveSelection(1);
    return;
  }
  if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    event.preventDefault();
    cycleFilter(event.key === "ArrowRight" ? 1 : -1);
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    pasteSelected();
    return;
  }
}

function messageOf(cause: unknown): string {
  return cause instanceof Error && cause.message ? cause.message : "操作失败，请稍后重试";
}

function notify(message: string): void {
  toast(message, "error");
}

function toast(message: string, tone: "info" | "success" | "warning" | "error"): void {
  void sol.ui.toast({ message, tone }).catch(() => {});
}

function callOptions(): { invocationId: string; signal: AbortSignal } | null {
  const current = context.value;
  if (!current) return null;
  return { invocationId: current.invocationId, signal: current.signal };
}

let pastePermissionPrompted = false;

/** macOS 自动回贴依赖辅助功能权限；首次失败时发起系统授权请求并给出指引。 */
async function ensurePastePermission(options: {
  invocationId: string;
  signal: AbortSignal;
}): Promise<boolean> {
  try {
    const [status] = await sol.host.getCapabilities(["clipboard:paste"], options);
    if (!status || status.osPermission !== "denied") return true;
    if (!pastePermissionPrompted) {
      pastePermissionPrompted = true;
      await sol.host.requestOsPermission("clipboard:paste", options).catch(() => {});
    }
    return false;
  } catch {
    // 能力查询失败时按可尝试处理，真正的错误由粘贴结果返回。
    return true;
  }
}

async function loadSettings(): Promise<void> {
  try {
    const snapshot = await sol.settings.get<{ limit: number }>();
    limit.value = normalizeLimit(snapshot.values.limit);
  } catch {
    limit.value = 60;
  }
}

function buildQuery(cursor?: string): HistoryQuery {
  return historyQuery(limit.value, filter.value, pinnedOnly.value, search.value, cursor);
}

function cacheKey(): string {
  return JSON.stringify([buildQuery(), activeCustomTab.value?.id, activeCustomTab.value?.itemIds]);
}

function cachePage(key: string): void {
  pageCache.delete(key);
  pageCache.set(key, { items: items.value, nextCursor: nextCursor.value });
  if (pageCache.size > CACHE_LIMIT) pageCache.delete(pageCache.keys().next().value!);
}

function retainedItems(): ClipboardHistoryItem[] {
  return [...items.value, ...[...pageCache.values()].flatMap((page) => page.items)];
}

function ensureSelection(): void {
  if (selectedId.value && filteredItems.value.some((item) => item.id === selectedId.value)) return;
  selectedId.value = filteredItems.value[0]?.id ?? null;
}

function releaseImage(itemId: string): void {
  const lease = leases.get(itemId);
  if (!lease) return;
  lease.release();
  leases.delete(itemId);
  const urls = { ...imageUrls.value };
  delete urls[itemId];
  imageUrls.value = urls;
}

function reconcileImages(): void {
  if (disposed) return;
  const wanted = new Map<string, { assetId: string; ready: boolean }>();
  for (const item of retainedItems()) {
    const primary = item.content.primary;
    if (primary.kind === "image") {
      // 宿主可能仍在落盘快照；此时资产尚未登记，提前取 URL 只会得到失败。
      wanted.set(item.id, { assetId: primary.assetId, ready: item.snapshotState !== "saving" });
    }
  }
  for (const [itemId, lease] of leases) {
    if (wanted.get(itemId)?.assetId !== lease.assetId) releaseImage(itemId);
  }
  const urls = { ...imageUrls.value };
  let urlsChanged = false;
  for (const itemId of Object.keys(urls)) {
    if (!wanted.has(itemId)) {
      delete urls[itemId];
      urlsChanged = true;
    }
  }
  if (urlsChanged) imageUrls.value = urls;
  const failed = { ...failedImages.value };
  let failedChanged = false;
  for (const itemId of Object.keys(failed)) {
    const entry = wanted.get(itemId);
    // 保存中的失败不算最终结果：快照完成后必须重新尝试，否则会永久显示“预览不可用”。
    if (!entry || entry.assetId !== failed[itemId] || !entry.ready) {
      delete failed[itemId];
      failedChanged = true;
    }
  }
  if (failedChanged) failedImages.value = failed;
  for (const [itemId, entry] of wanted) {
    if (!entry.ready || leases.has(itemId) || pendingImages.has(itemId)) continue;
    if (failed[itemId] === entry.assetId) continue;
    const assetId = entry.assetId;
    pendingImages.add(itemId);
    void sol.assets
      .getUrl(assetId)
      .then((asset) => {
        pendingImages.delete(itemId);
        const item = retainedItems().find((entry) => entry.id === itemId);
        const primary = item?.content.primary;
        if (disposed || primary?.kind !== "image" || primary.assetId !== assetId) {
          asset.release();
          return;
        }
        leases.set(itemId, { assetId, release: asset.release });
        imageUrls.value = { ...imageUrls.value, [itemId]: asset.url };
      })
      .catch(() => {
        pendingImages.delete(itemId);
        const item = retainedItems().find((entry) => entry.id === itemId);
        const primary = item?.content.primary;
        if (disposed || primary?.kind !== "image" || primary.assetId !== assetId) return;
        failedImages.value = { ...failedImages.value, [itemId]: assetId };
      });
  }
}

function imageFailed(itemId: string): void {
  const lease = leases.get(itemId);
  if (lease) failedImages.value = { ...failedImages.value, [itemId]: lease.assetId };
  releaseImage(itemId);
}

function reconcileGrants(): void {
  if (disposed) return;
  const wanted = new Set<string>();
  for (const item of retainedItems()) {
    for (const id of historyAssetIds(item)) wanted.add(id);
  }
  for (const id of historyAssets) {
    if (!wanted.has(id)) void sol.assets.release(id).catch(() => {});
  }
  historyAssets.clear();
  for (const id of wanted) historyAssets.add(id);
}

function trackGrants(page: ClipboardHistoryItem[]): void {
  for (const item of page) {
    for (const id of historyAssetIds(item)) historyAssets.add(id);
  }
}

function leadingIconKey(item: ClipboardHistoryItem): string | null {
  const primary = item.content.primary;
  if (primary.kind === "text") return null;
  if (primary.kind === "image") return iconKeyForName(imageTypeName(primary.mimeType));
  if (primary.kind !== "paths") return null;
  const first = primary.items[0];
  if (!first) return "type:generic";
  return pathIconKey(first);
}

function pathIconKey(path: PathItem): string {
  return path.kind === "folder" ? FOLDER_ICON_KEY : iconKeyForName(path.name);
}

function iconSource(key: string): IconRequest["source"] | null {
  if (key === FOLDER_ICON_KEY) return { kind: "system", object: "folder" };
  if (!key.startsWith("type:")) return null;
  const extension = key.slice("type:".length);
  return {
    kind: "file-type",
    name: extension === "generic" ? "clipboard" : `clipboard.${extension}`,
  };
}

function leadingIconUrl(item: ClipboardHistoryItem): string | null {
  const key = leadingIconKey(item);
  return key ? (iconUrls.value[key] ?? null) : null;
}

function pathIconUrl(path: PathItem): string | null {
  return iconUrls.value[pathIconKey(path)] ?? null;
}

function reconcileIcons(): void {
  if (disposed) return;
  const wanted = new Map<string, IconRequest["source"]>();
  const add = (key: string): void => {
    if (wanted.has(key)) return;
    const source = iconSource(key);
    if (source) wanted.set(key, source);
  };
  for (const item of retainedItems()) {
    const key = leadingIconKey(item);
    if (key) add(key);
    for (const path of pathsOf(item)) add(pathIconKey(path));
  }
  wantedIconKeys = new Set(wanted.keys());
  for (const [key, lease] of iconLeases) {
    if (wanted.has(key)) continue;
    lease.release();
    void sol.assets.release(lease.assetId).catch(() => {});
    iconLeases.delete(key);
    const urls = { ...iconUrls.value };
    delete urls[key];
    iconUrls.value = urls;
  }
  const queue = [...wanted].filter(([key]) => !iconLeases.has(key) && !pendingIcons.has(key));
  for (const [key] of queue) pendingIcons.add(key);
  let cursor = 0;
  const workerCount = Math.min(ICON_CONCURRENCY, queue.length);
  for (let worker = 0; worker < workerCount; worker += 1) {
    void (async () => {
      while (!disposed && cursor < queue.length) {
        const entry = queue[cursor++];
        if (!entry) break;
        const [key, source] = entry;
        let assetId: string | null = null;
        try {
          const asset = await sol.icons.resolve({ source, size: 32 });
          assetId = asset.assetId;
          const url = await sol.assets.getUrl(assetId);
          if (disposed || !wantedIconKeys.has(key)) {
            url.release();
            void sol.assets.release(assetId).catch(() => {});
            continue;
          }
          iconLeases.set(key, { assetId, release: url.release });
          iconUrls.value = { ...iconUrls.value, [key]: url.url };
        } catch {
          if (assetId) void sol.assets.release(assetId).catch(() => {});
          // 系统未注册该类型图标时保留通用文件图标。
        } finally {
          pendingIcons.delete(key);
        }
      }
    })();
  }
}

async function refresh(): Promise<void> {
  if (disposed) return;
  const token = ++requestToken;
  const revisionAtStart = historyRevision;
  let refreshAgain = false;
  let loaded = false;
  loading.value = true;
  loadingMore.value = false;
  try {
    const cached = !historyDirty ? pageCache.get(cacheKey()) : undefined;
    if (cached) {
      loaded = true;
      items.value = cached.items;
      nextCursor.value = cached.nextCursor;
      cachePage(cacheKey());
      ensureSelection();
      reconcileImages();
      reconcileIcons();
      reconcileGrants();
      return;
    }
    const tab = activeCustomTab.value;
    const result = tab
      ? await loadCustomTabItems(tab, (id) => sol.clipboard.history.get(id))
      : null;
    const page = result
      ? { items: result.items, nextCursor: undefined }
      : await sol.clipboard.history.list(buildQuery());
    trackGrants(page.items);
    if (token === requestToken) {
      loaded = true;
      if (tab && result?.missingIds.length) {
        const missing = new Set(result.missingIds);
        customTabs.value = customTabs.value.map((entry) =>
          entry.id === tab.id
            ? { ...entry, itemIds: entry.itemIds.filter((id) => !missing.has(id)) }
            : entry,
        );
        persistCustomTabs(customTabs.value);
      }
      items.value = page.items;
      nextCursor.value = page.nextCursor;
      historyDirty = historyRevision !== revisionAtStart;
      if (!historyDirty) cachePage(cacheKey());
      ensureSelection();
      reconcileImages();
      reconcileIcons();
    }
    reconcileGrants();
    if (token === requestToken && historyDirty && isHistoryAtFirstPage()) refreshAgain = true;
  } catch (cause) {
    if (token === requestToken) notify(messageOf(cause));
  } finally {
    if (token === requestToken) {
      loading.value = false;
      loadingMore.value = false;
      if (refreshAgain) void refresh();
      else if (loaded && nextCursor.value && filteredItems.value.length < requestLimit(limit.value))
        void loadMore();
    }
  }
}

async function loadMore(): Promise<void> {
  if (disposed || !nextCursor.value || loading.value || loadingMore.value) return;
  const cursor = nextCursor.value;
  const token = ++requestToken;
  let loaded = false;
  loadingMore.value = true;
  try {
    const page = await sol.clipboard.history.list(buildQuery(cursor));
    trackGrants(page.items);
    if (token === requestToken) {
      loaded = true;
      const known = new Set(items.value.map((item) => item.id));
      items.value = [...items.value, ...page.items.filter((item) => !known.has(item.id))];
      nextCursor.value = page.nextCursor;
      if (!historyDirty) cachePage(cacheKey());
      ensureSelection();
      reconcileImages();
      reconcileIcons();
    }
    reconcileGrants();
  } catch (cause) {
    if (token === requestToken) notify(messageOf(cause));
  } finally {
    if (token === requestToken) {
      loadingMore.value = false;
      if (loaded && nextCursor.value && filteredItems.value.length < requestLimit(limit.value))
        void loadMore();
    }
  }
}

function scrollSelected(): void {
  void nextTick(() => {
    listEl.value
      ?.querySelector<HTMLElement>('[data-selected="true"]')
      ?.scrollIntoView({ block: "nearest" });
  });
}

function isHistoryAtFirstPage(): boolean {
  return !historyViewport || historyViewport.scrollTop <= FIRST_PAGE_OFFSET;
}

function syncHistoryViewport(): void {
  const next = listEl.value?.closest<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? null;
  if (historyViewport === next) return;
  historyViewport?.removeEventListener("scroll", onHistoryScroll);
  historyViewport = next;
  historyViewport?.addEventListener("scroll", onHistoryScroll, { passive: true });
}

function onHistoryScroll(): void {
  if (historyDirty && !loading.value && isHistoryAtFirstPage()) void refresh();
}

function moveSelection(delta: number): void {
  if (!filteredItems.value.length) return;
  const currentIndex = filteredItems.value.findIndex((item) => item.id === selectedId.value);
  const nextIndex = nextSelectionIndex(currentIndex, delta, filteredItems.value.length);
  if (nextIndex < 0) return;
  selectedId.value = filteredItems.value[nextIndex]!.id;
  scrollSelected();
}

function applySubInput(value: string, focus = false): void {
  void sol.ui
    .setSubInput({ value, placeholder: "搜索剪贴板文本、文件名或路径…", focus })
    .catch(() => {});
}

function stripTrigger(query: string): string {
  const trimmed = query.trim();
  const lower = trimmed.toLowerCase();
  for (const trigger of ["剪贴板", "clipboard", "cb"]) {
    if (!lower.startsWith(trigger)) continue;
    const rest = trimmed.slice(trigger.length);
    if (rest === "" || /^[\s:：]/.test(rest)) {
      return rest.replace(/^[\s:：]+/, "").trim();
    }
  }
  return trimmed;
}

function selectedItem(): ClipboardHistoryItem | null {
  return previewItem.value;
}

async function pasteItem(item: ClipboardHistoryItem): Promise<void> {
  if (pastingId.value || actionBusy.value) return;
  const options = callOptions();
  if (!options) return;
  selectedId.value = item.id;
  pastingId.value = item.id;
  try {
    if (!(await ensurePastePermission(options))) {
      toast("自动粘贴需要辅助功能权限，请在系统设置中允许 Sol。", "error");
      return;
    }
    const result = await sol.clipboard.paste(item.id, options);
    const feedback = pasteFeedback(result);
    if (feedback) toast(feedback.message, feedback.tone);
    try {
      const state = await sol.window.getState(options);
      if (shouldHideAfterPaste(result, state.alwaysOnTop)) await sol.window.hide();
    } catch {
      // 窗口状态不可用时保留当前页面，避免吞掉粘贴结果。
    }
  } catch (cause) {
    toast(messageOf(cause), "error");
  } finally {
    pastingId.value = null;
  }
}

function pasteSelected(): void {
  const item = selectedItem();
  if (item) void pasteItem(item);
}

function imagePayloadOf(item: ClipboardHistoryItem) {
  const primary = item.content.primary;
  return primary.kind === "image" ? primary : null;
}

async function exportImage(item: ClipboardHistoryItem): Promise<void> {
  if (pastingId.value || actionBusy.value) return;
  const options = callOptions();
  const image = imagePayloadOf(item);
  if (!options || !image) return;
  const token = `export:${item.id}`;
  actionBusy.value = token;
  try {
    await sol.assets.export(
      image.assetId,
      { suggestedName: imageExportName(item.createdAt, image.mimeType) },
      options,
    );
  } catch (cause) {
    notify(messageOf(cause));
  } finally {
    if (actionBusy.value === token) actionBusy.value = null;
    focusProxy();
  }
}

async function togglePin(item: ClipboardHistoryItem): Promise<void> {
  if (pastingId.value || actionBusy.value) return;
  const options = callOptions();
  if (!options) return;
  const token = `pin:${item.id}`;
  const next = !item.pinned;
  actionBusy.value = token;
  item.pinned = next;
  try {
    await sol.clipboard.history.pin(item.id, next, options);
  } catch (cause) {
    item.pinned = !next;
    notify(messageOf(cause));
  } finally {
    if (actionBusy.value === token) actionBusy.value = null;
    focusProxy();
  }
}

async function removeItem(item: ClipboardHistoryItem): Promise<void> {
  if (pastingId.value || actionBusy.value) return;
  const options = callOptions();
  if (!options) return;
  const token = `delete:${item.id}`;
  actionBusy.value = token;
  try {
    await sol.clipboard.history.remove([item.id], options);
    if (customTabs.value.some((tab) => tab.itemIds.includes(item.id))) {
      const cleaned = customTabs.value.map((tab) =>
        tab.itemIds.includes(item.id)
          ? { ...tab, itemIds: tab.itemIds.filter((id) => id !== item.id) }
          : tab,
      );
      customTabs.value = cleaned;
      persistCustomTabs(cleaned);
    }
    if (selectedId.value === item.id) selectedId.value = null;
    await refresh();
    toast("已删除该条记录", "success");
  } catch (cause) {
    notify(messageOf(cause));
  } finally {
    if (actionBusy.value === token) actionBusy.value = null;
    focusProxy();
  }
}

function removeSelected(): void {
  const item = selectedItem();
  if (item) void removeItem(item);
}

function togglePinSelected(): void {
  const item = selectedItem();
  if (item) void togglePin(item);
}

async function revealPath(path: PathItem): Promise<void> {
  if (path.availability !== "available" || actionBusy.value || pastingId.value) return;
  const options = callOptions();
  if (!options) return;
  const token = `reveal:${path.pathToken}`;
  actionBusy.value = token;
  try {
    await sol.files.reveal(path.pathToken, options);
  } catch (cause) {
    notify(messageOf(cause));
  } finally {
    if (actionBusy.value === token) actionBusy.value = null;
    focusProxy();
  }
}

function onListKeydown(event: KeyboardEvent): void {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    moveSelection(event.key === "ArrowDown" ? 1 : -1);
    return;
  }
  if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    event.preventDefault();
    cycleFilter(event.key === "ArrowRight" ? 1 : -1);
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    pasteSelected();
    return;
  }
  if (event.key === "Delete" || event.key === "Backspace") {
    event.preventDefault();
    removeSelected();
    return;
  }
  if (event.key.toLowerCase() === "p") {
    event.preventDefault();
    togglePinSelected();
  }
}

function pathsOf(item: ClipboardHistoryItem): PathItem[] {
  const primary = item.content.primary;
  return primary.kind === "paths" ? primary.items : [];
}

function textOf(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  return primary.kind === "text" ? primary.text || item.preview : item.preview;
}

function titleOf(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  if (imagePathsOf(item).length) return summaryText(item);
  if (primary.kind === "image") return primary.name || "图片";
  if (primary.kind === "paths") return summaryText(item);
  return textOf(item);
}

function labelOf(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  if (primary.kind === "image" && primary.name) return primary.name;
  return summaryText(item);
}

function metaOf(item: ClipboardHistoryItem): string[] {
  const kind = kindOf(item);
  if (kind === "image") {
    if (imagePathsOf(item).length) return ["图片"];
    const image = imagePayloadOf(item);
    const format = image?.mimeType.split("/")[1]?.toUpperCase() ?? "";
    const dimensions =
      image && image.width > 0 && image.height > 0 ? `${image.width}×${image.height}` : "";
    return [format, dimensions, image ? formatBytes(image.byteSize) : ""].filter(Boolean);
  }
  return [kindLabel(kind)];
}

function pathHint(path: PathItem): string {
  const modified = formatStamp(path.modifiedAt);
  return [formatBytes(path.byteSize), modified ? `修改于 ${modified}` : ""]
    .filter(Boolean)
    .join("\n");
}

function submitSearch(): void {
  if (searchTimer) {
    clearTimeout(searchTimer);
    searchTimer = undefined;
  }
  nextCursor.value = undefined;
  void refresh();
}

const settingsReady = loadSettings();
const customTabsReady = loadCustomTabs().then((loaded) => {
  if (!disposed) customTabs.value = loaded;
});
const unsubscribeSettings = sol.settings.onChange<{ limit?: number }>((snapshot) => {
  const nextLimit = normalizeLimit(snapshot.values.limit);
  if (nextLimit !== limit.value) {
    limit.value = nextLimit;
    pageCache.clear();
    if (!loading.value) void refresh();
  }
});
const unsubscribeEnter = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  const next = stripTrigger(ctx.input?.kind === "text" ? ctx.input.text : ctx.query);
  skipDebounce = next !== search.value;
  search.value = next;
  applySubInput(next, true);
  loading.value = true;
  void nextTick(focusProxy);
  void Promise.all([settingsReady, customTabsReady]).then(() => refresh());
});
const unsubscribeHistory = sol.clipboard.history.onChange(() => {
  historyRevision++;
  historyDirty = true;
  pageCache.clear();
  if (!loading.value && isHistoryAtFirstPage()) void refresh();
});
const unsubscribeSubInput = sol.ui.onSubInput((event) => {
  if (event.event === "navigate") {
    if (event.direction === "up" || event.direction === "down") {
      moveSelection(event.direction === "down" ? 1 : -1);
    } else if (event.direction === "left" || event.direction === "right") {
      cycleFilter(event.direction === "right" ? 1 : -1);
    }
    return;
  }
  if (event.event === "change") {
    if (event.value !== search.value) {
      search.value = event.value;
      applySubInput(event.value);
    }
    return;
  }
  if (event.value !== search.value) {
    skipDebounce = true;
    search.value = event.value;
  }
  // Header 回车与列表回车一致：粘贴当前选中项；没有可粘贴项时才刷新搜索。
  if (selectedItem()) pasteSelected();
  else submitSearch();
});
void sol.commands.ready();

watch(search, () => {
  if (skipDebounce) {
    skipDebounce = false;
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = undefined;
    }
    return;
  }
  nextCursor.value = undefined;
  if (searchTimer) clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    searchTimer = undefined;
    void refresh();
  }, 200);
});
watch([filter, pinnedOnly, activeCustomTabId], () => {
  ensureSelection();
  void refresh();
});
watch([timeFilter, customTimeRange], () => {
  ensureSelection();
  if (historyDirty) void refresh();
  else if (nextCursor.value && filteredItems.value.length < requestLimit(limit.value))
    void loadMore();
});

const clock = setInterval(() => {
  now.value = Date.now();
}, 30_000);

watch(
  customTabs,
  () => {
    void nextTick(updateCustomTabsMask);
  },
  { deep: true },
);

onMounted(() => {
  window.addEventListener("pointermove", onWindowPointerMove);
  window.addEventListener("pointerup", onWindowPointerUp);
  window.addEventListener("pointercancel", onWindowPointerUp);
  customTabResizeObserver = new ResizeObserver(updateCustomTabsMask);
  if (customTabStripRef.value) customTabResizeObserver.observe(customTabStripRef.value);
  updateCustomTabsMask();
  loadMoreObserver = new IntersectionObserver(
    (entries) => {
      if (
        entries.some((entry) => entry.isIntersecting) &&
        nextCursor.value &&
        !loading.value &&
        !loadingMore.value
      ) {
        void loadMore();
      }
    },
    { rootMargin: "120px" },
  );
  if (loadMoreSentinel.value) loadMoreObserver.observe(loadMoreSentinel.value);
});

watch(loadMoreSentinel, (element) => {
  if (!loadMoreObserver) return;
  loadMoreObserver.disconnect();
  if (element) loadMoreObserver.observe(element);
});

watch(
  previewItem,
  (item) => {
    const revision = ++detailRevision;
    for (const release of detailLeases.values()) release();
    detailLeases.clear();
    detailImageUrls.value = {};
    failedDetailImages.value = {};
    if (!item || item.snapshotState === "saving") return;
    for (const path of imagePathsOf(item)) {
      const id = path.snapshotAssetId;
      if (!id) continue;
      void sol.assets
        .getUrl(id)
        .then((asset) => {
          if (disposed || revision !== detailRevision) {
            asset.release();
            return;
          }
          detailLeases.set(id, asset.release);
          detailImageUrls.value = { ...detailImageUrls.value, [id]: asset.url };
        })
        .catch(() => {
          if (!disposed && revision === detailRevision) {
            failedDetailImages.value = { ...failedDetailImages.value, [id]: true };
          }
        });
    }
  },
  { immediate: true },
);

watch(
  listEl,
  () => {
    void nextTick(syncHistoryViewport);
  },
  { flush: "post" },
);

onBeforeUnmount(() => {
  disposed = true;
  requestToken++;
  window.removeEventListener("pointermove", onWindowPointerMove);
  window.removeEventListener("pointerup", onWindowPointerUp);
  window.removeEventListener("pointercancel", onWindowPointerUp);
  loadMoreObserver?.disconnect();
  customTabResizeObserver?.disconnect();
  historyViewport?.removeEventListener("scroll", onHistoryScroll);
  historyViewport = null;
  unsubscribeEnter();
  unsubscribeSettings();
  unsubscribeHistory();
  unsubscribeSubInput();
  void sol.ui.setSubInput(null).catch(() => {});
  if (searchTimer) clearTimeout(searchTimer);
  clearInterval(clock);
  for (const lease of leases.values()) lease.release();
  detailRevision++;
  for (const release of detailLeases.values()) release();
  detailLeases.clear();
  leases.clear();
  for (const lease of iconLeases.values()) {
    lease.release();
    void sol.assets.release(lease.assetId).catch(() => {});
  }
  iconLeases.clear();
  for (const id of historyAssets) void sol.assets.release(id).catch(() => {});
  historyAssets.clear();
  pageCache.clear();
  pendingImages.clear();
  pendingIcons.clear();
});
</script>

<template>
  <div
    class="@container/clipboard flex h-full min-w-0 flex-col bg-background text-foreground"
    @click="onRootClick"
  >
    <input
      ref="proxy"
      class="sr-only"
      :value="search"
      aria-label="搜索剪贴板历史"
      autocomplete="off"
      spellcheck="false"
      @input="onProxyInput"
      @keydown="onProxyKeydown"
    />
    <header
      class="flex h-10 shrink-0 items-center gap-1.5 border-b border-border-subtle bg-background/95 px-2.5"
    >
      <div
        class="flex shrink-0 items-center gap-0.5 rounded-lg bg-sidebar p-0.5 border border-border-subtle"
        role="group"
        aria-label="筛选剪贴板类型"
      >
        <button
          v-for="chip in filterChips"
          :key="chip.id"
          type="button"
          class="inline-flex h-6 items-center justify-center rounded-md px-2 text-xs leading-none font-medium transition-[background-color,color,box-shadow] duration-[110ms] focus-visible:bg-hover-background"
          :class="
            activeCustomTabId === null && filter === chip.id
              ? 'bg-card font-medium text-foreground shadow-[var(--shadow-xs)]'
              : 'text-muted-foreground hover:text-foreground'
          "
          :aria-pressed="activeCustomTabId === null && filter === chip.id"
          @click="selectBuiltInFilter(chip.id)"
        >
          {{ chip.label }}
        </button>
      </div>
      <div
        ref="customTabStripRef"
        class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto py-1"
        :class="customTabMask"
        role="group"
        aria-label="自定义分组 Tab"
        @wheel="onCustomTabsWheel"
        @scroll="updateCustomTabsMask"
      >
        <div
          v-for="tab in customTabs"
          :key="tab.id"
          :data-custom-tab-id="tab.id"
          class="group relative inline-flex h-7 shrink-0 items-center rounded-md transition-colors duration-100"
          :class="[
            dragOverTabId === tab.id
              ? 'bg-primary/15 text-primary outline-1 outline-primary -outline-offset-1'
              : activeCustomTabId === tab.id
                ? 'bg-primary font-medium text-primary-foreground'
                : draggingItemId
                  ? 'bg-[var(--chip)] text-muted-foreground outline-1 outline-dashed outline-muted-foreground/50 -outline-offset-1 hover:text-foreground'
                  : 'bg-[var(--chip)] text-muted-foreground hover:bg-[var(--chip-hover)] hover:text-foreground',
          ]"
        >
          <button
            type="button"
            class="inline-flex h-full items-center gap-1.5 px-2 text-xs leading-none outline-none"
            :aria-pressed="activeCustomTabId === tab.id"
            @click="selectCustomTab(tab.id)"
          >
            <span class="max-w-24 truncate leading-none">{{ tab.name }}</span>
            <span
              v-if="tab.itemIds.length > 0"
              class="text-[10px] leading-none tabular-nums opacity-70"
            >
              {{ tab.itemIds.length }}
            </span>
          </button>
          <button
            type="button"
            class="inline-flex h-4 w-0 shrink-0 scale-75 items-center justify-center overflow-hidden rounded opacity-0 transition-all duration-150 ease-out group-hover:mr-1 group-hover:w-4 group-hover:scale-100 group-hover:opacity-75 hover:opacity-100! focus-visible:mr-1 focus-visible:w-4 focus-visible:scale-100 focus-visible:opacity-100"
            :class="
              activeCustomTabId === tab.id
                ? 'hover:bg-primary-foreground/15'
                : 'hover:bg-background/70'
            "
            :aria-label="`删除 ${tab.name}`"
            title="删除分组"
            @click.stop="requestDeleteCustomTab(tab)"
          >
            <PhX class="size-2.5 shrink-0" aria-hidden="true" />
          </button>
        </div>
        <input
          v-if="addingTab"
          ref="newTabInput"
          v-model="newTabName"
          type="text"
          maxlength="24"
          placeholder="分组名…"
          aria-label="新建分组名称"
          class="h-7 w-20 shrink-0 rounded-md border border-border bg-background px-2 text-xs leading-none text-foreground outline-none focus:border-primary"
          @click.stop
          @keydown.enter.prevent="confirmAddTab"
          @keydown.escape.prevent="cancelAddTab"
          @blur="confirmAddTab"
        />
        <button
          v-else
          type="button"
          class="inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-hover-background hover:text-foreground"
          title="新建分组 Tab"
          aria-label="新建分组 Tab"
          @click.stop="startAddTab"
        >
          <PhPlus class="size-3.5" aria-hidden="true" />
        </button>
      </div>
      <div class="flex shrink-0 items-center gap-0.5">
        <TimePickerPopover
          v-model:filter="timeFilter"
          v-model:custom-range="customTimeRange"
          @close="focusProxy"
        />
        <button
          type="button"
          class="inline-flex size-7 shrink-0 items-center justify-center rounded-md border border-transparent transition-[background-color,border-color,color] duration-[110ms] focus-visible:bg-hover-background"
          :class="
            pinnedOnly
              ? 'border-border bg-accent text-accent-foreground'
              : 'text-muted-foreground hover:bg-hover-background hover:text-foreground'
          "
          :title="pinnedOnly ? '显示全部记录' : '仅看收藏'"
          aria-label="仅看收藏"
          :aria-pressed="pinnedOnly"
          @click="pinnedOnly = !pinnedOnly"
        >
          <PhStar class="size-3.5" :weight="pinnedOnly ? 'fill' : 'regular'" aria-hidden="true" />
        </button>
      </div>
    </header>
    <div class="flex min-h-0 flex-1">
      <div
        class="flex min-h-0 min-w-0 flex-1 flex-col bg-sidebar text-sidebar-foreground @min-[600px]/clipboard:w-[265px] @min-[600px]/clipboard:flex-none @min-[820px]/clipboard:w-[280px]"
      >
        <ScrollArea
          :horizontal="false"
          class="sol-clipboard-scroll min-h-0 flex-1"
          aria-label="剪贴板历史列表"
        >
          <div v-if="loading && !filteredItems.length" role="status">
            <div
              v-for="row in 6"
              :key="row"
              class="flex items-start gap-3 border-border px-3 py-3"
              :class="row > 1 ? 'border-t' : ''"
            >
              <span
                class="mt-0.5 size-7 shrink-0 animate-pulse rounded bg-muted motion-reduce:animate-none"
              ></span>
              <span class="min-w-0 flex-1 space-y-2 pt-1">
                <span
                  class="block h-3 animate-pulse rounded-full bg-muted motion-reduce:animate-none"
                  :class="row % 2 ? 'w-2/5' : 'w-3/5'"
                ></span>
                <span
                  class="block h-2.5 w-20 animate-pulse rounded-full bg-muted/70 motion-reduce:animate-none"
                ></span>
              </span>
              <span
                class="mt-1 h-2.5 w-10 shrink-0 animate-pulse rounded-full bg-muted/70 motion-reduce:animate-none"
              ></span>
            </div>
            <span class="sr-only">正在读取…</span>
          </div>
          <EmptyState
            v-else-if="!filteredItems.length"
            class="min-h-full"
            :title="
              activeCustomTab
                ? `拖入剪贴板记录即可添加到「${activeCustomTab.name}」`
                : hasFilters
                  ? '没有匹配的记录'
                  : '暂无剪贴板历史'
            "
          >
            <template #icon>
              <PhClipboardText class="size-5" aria-hidden="true" />
            </template>
          </EmptyState>
          <div v-else>
            <ul
              ref="listEl"
              data-history-list
              class="space-y-0.5 p-2 outline-none"
              tabindex="0"
              aria-label="剪贴板历史"
              @keydown="onListKeydown"
            >
              <li
                v-for="item in filteredItems"
                :key="item.id"
                class="relative scroll-my-2 rounded-lg border transition-[background-color,border-color,box-shadow] duration-[100ms] select-none"
                :class="[
                  selectedId === item.id
                    ? 'border-border bg-card shadow-[var(--shadow-xs)]'
                    : 'border-transparent hover:bg-sidebar-accent',
                  draggingItemId === item.id ? 'opacity-50' : '',
                ]"
                :data-selected="selectedId === item.id ? 'true' : undefined"
                @pointerdown="onItemPointerDown(item, $event)"
              >
                <button
                  type="button"
                  class="flex w-full items-center gap-2.5 px-2.5 py-2.5 text-left outline-none disabled:cursor-not-allowed disabled:opacity-60"
                  :title="!canAct ? '请重新打开剪贴板历史后再粘贴' : undefined"
                  :aria-label="`选择${kindLabel(kindOf(item))}：${labelOf(item)}`"
                  :aria-current="selectedId === item.id ? 'true' : undefined"
                  :disabled="!canAct || pastingId !== null || actionBusy !== null"
                  @click="selectItem(item)"
                  @dblclick="pasteItem(item)"
                  @focus="selectedId = item.id"
                >
                  <span class="flex w-9 shrink-0 items-center justify-center text-muted-foreground">
                    <span
                      v-if="kindOf(item) === 'image'"
                      class="flex h-6 w-9 items-center justify-center overflow-hidden rounded-sm bg-muted"
                    >
                      <img
                        v-if="imageUrls[item.id]"
                        :src="imageUrls[item.id]"
                        alt=""
                        class="size-full object-cover"
                        @error="imageFailed(item.id)"
                      />
                      <PhImage v-else class="size-4" aria-hidden="true" />
                    </span>
                    <PhTextAa
                      v-else-if="kindOf(item) === 'text'"
                      class="size-5"
                      aria-hidden="true"
                    />
                    <img
                      v-else-if="leadingIconUrl(item)"
                      :src="leadingIconUrl(item) ?? ''"
                      alt=""
                      class="size-6"
                    />
                    <PhFile v-else-if="kindOf(item) === 'file'" class="size-5" aria-hidden="true" />
                    <PhFolder v-else class="size-5" aria-hidden="true" />
                  </span>
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-sm leading-snug text-foreground">
                      {{ (kindOf(item) === "text" ? textOf(item) : titleOf(item)) || "空文本" }}
                    </span>
                    <span
                      class="mt-0.5 flex items-center gap-x-1.5 overflow-hidden text-[11px] leading-none text-muted-foreground"
                    >
                      <span
                        v-for="(value, index) in metaOf(item)"
                        :key="index"
                        class="truncate whitespace-nowrap"
                      >
                        {{ value }}
                      </span>
                      <span v-if="item.pinned" class="inline-flex items-center" title="已收藏">
                        <PhStar class="size-3 text-foreground" weight="fill" aria-hidden="true" />
                        <span class="sr-only">已收藏</span>
                      </span>
                      <span v-if="item.snapshotState === 'saving'">保存中</span>
                    </span>
                  </span>
                  <span class="shrink-0 text-xs tabular-nums text-muted-foreground">
                    {{ formatAgo(item.createdAt, now) }}
                  </span>
                </button>
              </li>
            </ul>
            <div
              ref="loadMoreSentinel"
              class="flex items-center justify-center"
              :class="loadingMore ? 'h-8' : 'h-px'"
            >
              <PhCircleNotch
                v-if="loadingMore"
                class="size-4 animate-spin text-muted-foreground"
                aria-label="正在加载更多"
              />
            </div>
          </div>
        </ScrollArea>
      </div>
      <div
        class="hidden w-px shrink-0 bg-sidebar-border @min-[600px]/clipboard:block"
        aria-hidden="true"
      ></div>
      <div class="hidden min-h-0 min-w-0 flex-1 flex-col bg-background @min-[600px]/clipboard:flex">
        <template v-if="previewItem">
          <div
            class="flex shrink-0 items-center gap-3 border-b border-border-subtle bg-card/55 px-4 py-3"
          >
            <span
              class="flex size-9 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-border-subtle bg-card text-muted-foreground shadow-[var(--shadow-xs)]"
            >
              <img
                v-if="kindOf(previewItem) === 'image' && imageUrls[previewItem.id]"
                :src="imageUrls[previewItem.id]"
                alt=""
                class="size-full object-cover"
              />
              <PhImage
                v-else-if="kindOf(previewItem) === 'image'"
                class="size-5"
                aria-hidden="true"
              />
              <PhTextAa
                v-else-if="kindOf(previewItem) === 'text'"
                class="size-5"
                aria-hidden="true"
              />
              <img
                v-else-if="leadingIconUrl(previewItem)"
                :src="leadingIconUrl(previewItem) ?? ''"
                alt=""
                class="size-6"
              />
              <PhFile
                v-else-if="kindOf(previewItem) === 'file'"
                class="size-5"
                aria-hidden="true"
              />
              <PhFolder v-else class="size-5" aria-hidden="true" />
            </span>
            <div class="min-w-0 flex-1">
              <div
                class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-sm leading-snug"
              >
                <span
                  class="max-w-full truncate font-medium text-foreground"
                  :title="previewTitle"
                  >{{ previewTitle }}</span
                >
                <span
                  v-for="(value, index) in previewValues"
                  :key="`${index}-${value}`"
                  class="text-xs text-muted-foreground"
                  >{{ value }}</span
                >
              </div>
              <div
                class="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs leading-none text-muted-foreground"
              >
                <span class="tabular-nums">{{ formatStamp(previewItem.createdAt) }}</span>
                <template v-if="previewSnapshotLabel">
                  <span
                    :class="
                      previewItem.snapshotState === 'failed' ||
                      previewItem.snapshotState === 'partial'
                        ? 'text-destructive'
                        : ''
                    "
                    >{{ previewSnapshotLabel }}</span
                  >
                </template>
              </div>
            </div>
            <div class="flex shrink-0 items-center gap-0.5">
              <Button
                v-if="detectedFormatLabel"
                variant="ghost"
                size="icon-xs"
                :class="beautifyEnabled ? 'bg-muted text-foreground' : ''"
                :aria-pressed="beautifyEnabled"
                aria-label="美化预览"
                :title="beautifyEnabled ? '显示原文' : `美化 ${detectedFormatLabel}`"
                @click="beautifyEnabled = !beautifyEnabled"
              >
                <PhMagicWand class="size-4" />
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label="收藏"
                :aria-pressed="previewItem.pinned"
                :title="previewItem.pinned ? '取消收藏' : '收藏'"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="previewItem && togglePin(previewItem)"
              >
                <PhStar class="size-4" :weight="previewItem.pinned ? 'fill' : 'regular'" />
              </Button>
              <Button
                v-if="imagePayloadOf(previewItem)"
                variant="ghost"
                size="icon-xs"
                aria-label="保存图片"
                title="保存图片"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="previewItem && exportImage(previewItem)"
              >
                <PhDownloadSimple class="size-4" />
              </Button>
              <Button
                v-if="previewRevealPath"
                variant="ghost"
                size="icon-xs"
                :aria-label="revealLabel"
                :title="revealLabel"
                :disabled="!canAct || actionBusy !== null"
                @click="previewRevealPath && revealPath(previewRevealPath)"
              >
                <PhArrowSquareOut class="size-4" />
              </Button>
              <Button
                v-if="activeCustomTabId"
                variant="ghost"
                size="icon-xs"
                aria-label="从当前分组移出"
                title="从当前分组移出"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="previewItem && removeFromActiveCustomTab(previewItem)"
              >
                <PhFolderMinus class="size-4" />
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                class="text-muted-foreground hover:text-destructive"
                aria-label="删除"
                title="删除"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="previewItem && removeItem(previewItem)"
              >
                <PhTrash class="size-4" />
              </Button>
              <Button
                variant="default"
                size="icon-xs"
                aria-label="粘贴"
                title="粘贴"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="pasteSelected"
              >
                <PhClipboard class="size-4" />
              </Button>
            </div>
          </div>
          <ScrollArea
            :horizontal="false"
            class="sol-clipboard-scroll min-h-0 flex-1"
            aria-label="剪贴板条目预览"
            @click.stop
          >
            <template v-if="kindOf(previewItem) === 'text'">
              <div
                v-if="beautified?.html"
                class="sol-markdown select-text px-4 py-2.5 text-sm leading-7"
                @click="onMarkdownClick"
                v-html="beautified.html"
              ></div>
              <pre
                v-else-if="beautified?.code"
                class="m-0 select-text whitespace-pre-wrap wrap-anywhere px-4 py-2.5 font-mono text-xs leading-relaxed text-foreground"
                >{{ beautified.code }}</pre>
              <p
                v-else
                class="select-text px-4 py-2.5 text-sm leading-7 whitespace-pre-wrap wrap-anywhere text-foreground"
              >
                {{ textOf(previewItem) || "（空文本）" }}
              </p>
            </template>

            <template v-else-if="kindOf(previewItem) === 'image'">
              <div v-if="imagePathsOf(previewItem).length" class="flex flex-col gap-3 px-4 py-2.5">
                <div
                  v-for="(path, index) in imagePathsOf(previewItem)"
                  :key="index"
                  class="flex min-h-24 items-center justify-center"
                >
                  <img
                    v-if="
                      path.snapshotAssetId &&
                      detailImageUrls[path.snapshotAssetId] &&
                      !failedDetailImages[path.snapshotAssetId]
                    "
                    :src="detailImageUrls[path.snapshotAssetId]"
                    :alt="path.name || `图片 ${index + 1}`"
                    class="max-h-64 w-full object-contain"
                    @error="failedDetailImages[path.snapshotAssetId!] = true"
                  />
                  <span v-else class="text-xs text-muted-foreground">{{
                    path.availability === "failed" ||
                    path.availability === "missing" ||
                    (path.snapshotAssetId && failedDetailImages[path.snapshotAssetId])
                      ? "预览不可用"
                      : "正在加载图片…"
                  }}</span>
                </div>
              </div>
              <div
                v-else-if="imageUrls[previewItem.id]"
                class="flex items-center justify-center px-4 py-2.5"
              >
                <img
                  :src="imageUrls[previewItem.id]"
                  alt="图片预览"
                  class="max-h-64 w-full object-contain"
                  @error="imageFailed(previewItem.id)"
                />
              </div>
              <div
                v-else
                class="flex h-40 items-center justify-center text-xs text-muted-foreground"
              >
                {{ failedImages[previewItem.id] ? "预览不可用" : "正在加载图片…" }}
              </div>
            </template>

            <ul v-else>
              <li
                v-for="(path, index) in previewPaths"
                :key="path.pathToken"
                class="flex cursor-pointer items-center gap-2 px-4 py-2.5 hover:bg-hover-background"
                :class="index > 0 ? 'border-t border-border' : ''"
                :title="pathHint(path)"
                @click.stop="previewItem && pasteItem(previewItem)"
              >
                <img
                  v-if="pathIconUrl(path)"
                  :src="pathIconUrl(path) ?? ''"
                  alt=""
                  class="size-5 shrink-0"
                />
                <PhFolder
                  v-else-if="path.kind === 'folder'"
                  class="size-5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <PhFile v-else class="size-5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="min-w-0 flex-1">
                  <span class="block truncate text-sm font-medium">{{
                    path.name || "未命名"
                  }}</span>
                  <span class="block truncate text-xs text-muted-foreground">{{
                    path.displayPath
                  }}</span>
                </span>
                <span
                  v-if="path.availability === 'missing'"
                  class="shrink-0 text-xs text-destructive"
                  >文件已丢失</span
                >
                <span
                  v-else-if="path.availability === 'saving'"
                  class="shrink-0 text-xs text-muted-foreground"
                  >保存中</span
                >
                <span
                  v-else-if="path.availability === 'failed' && previewPaths.length > 1"
                  class="shrink-0 text-xs text-destructive"
                  :title="path.error?.message"
                  >{{ path.error?.message || "保存失败" }}</span
                >
                <span
                  v-else-if="formatBytes(path.byteSize)"
                  class="shrink-0 text-xs tabular-nums text-muted-foreground"
                  >{{ formatBytes(path.byteSize) }}</span
                >
                <Button
                  v-if="path.availability === 'available'"
                  variant="ghost"
                  size="icon-xs"
                  :aria-label="revealLabel"
                  :title="revealLabel"
                  :disabled="!canAct || actionBusy !== null"
                  @click.stop="revealPath(path)"
                >
                  <PhArrowSquareOut class="size-3.5" />
                </Button>
              </li>
            </ul>
          </ScrollArea>
        </template>
        <div
          v-else
          class="flex h-full items-center justify-center p-6 text-center text-xs text-muted-foreground"
        >
          {{ loading ? "正在读取…" : "选择左侧记录以预览" }}
        </div>
      </div>
    </div>
    <div
      v-if="draggingItemId && dragGhostLabel"
      class="pointer-events-none fixed z-50 max-w-52 -translate-y-1/2 translate-x-3 truncate rounded-full border border-border bg-popover/95 px-2.5 py-1 text-xs font-medium text-popover-foreground shadow-lg backdrop-blur-sm"
      :style="{ left: `${dragGhostPos.x}px`, top: `${dragGhostPos.y}px` }"
    >
      {{ dragGhostLabel }}
    </div>
    <div
      v-if="draggingItemId"
      data-clipboard-trash
      class="fixed bottom-4 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-xl border px-3.5 py-2.5 text-xs font-medium shadow-xl transition-colors duration-100"
      :class="
        dragOverTrash
          ? 'border-destructive bg-destructive text-white'
          : 'border-border bg-popover/95 text-popover-foreground backdrop-blur-sm'
      "
    >
      <PhTrash class="size-4" aria-hidden="true" />
      {{ dragOverTrash ? "松开即可删除" : "拖到这里删除" }}
    </div>
  </div>
</template>
