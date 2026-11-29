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
import { Button, ScrollArea } from "@sol/ui";
import {
  PhArrowSquareOut,
  PhCircleNotch,
  PhClipboard,
  PhClipboardText,
  PhDownloadSimple,
  PhFile,
  PhFolder,
  PhImage,
  PhMagicWand,
  PhPushPin,
  PhPushPinSlash,
  PhTextAa,
  PhTrash,
} from "@phosphor-icons/vue";
import { beautifyText, detectTextFormat, formatLabel } from "./lib/beautify";
import {
  formatAgo,
  formatBytes,
  formatStamp,
  historyAssetIds,
  iconKeyForName,
  imageExportName,
  imageTypeName,
  kindLabel,
  kindOf,
  kindsForFilter,
  nextSelectionIndex,
  normalizeLimit,
  requestLimit,
  shouldHideAfterPaste,
  summaryText,
  type HistoryFilter,
} from "./lib/history";

const filterChips: { id: HistoryFilter; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "text", label: "文本" },
  { id: "image", label: "图片" },
  { id: "file", label: "文件" },
  { id: "folder", label: "目录" },
];

const items = ref<ClipboardHistoryItem[]>([]);
const context = ref<InvocationContext | null>(null);
const search = ref("");
const filter = ref<HistoryFilter>("all");
const pinnedOnly = ref(false);
const limit = ref(60);
const nextCursor = ref<string | undefined>();
const loading = ref(false);
const loadingMore = ref(false);
const pastingId = ref<string | null>(null);
const pasteNotice = ref<{ text: string; permission: boolean } | null>(null);
const actionBusy = ref<string | null>(null);
const selectedId = ref<string | null>(null);
const imageUrls = ref<Record<string, string>>({});
const iconUrls = ref<Record<string, string>>({});
const failedImages = ref<Record<string, string>>({});
const now = ref(Date.now());
// 文本默认按原文展示；美化只作为手动开关，避免复制代码或配置时被格式化后误判内容。
const beautifyEnabled = ref(false);
const listEl = ref<HTMLElement | null>(null);
const proxy = ref<HTMLInputElement | null>(null);
const loadMoreSentinel = ref<HTMLElement | null>(null);
let loadMoreObserver: IntersectionObserver | undefined;

const FOLDER_ICON_KEY = "system:folder";
const ICON_CONCURRENCY = 4;
const leases = new Map<string, { assetId: string; release: () => void }>();
const iconLeases = new Map<string, { assetId: string; release: () => void }>();
const historyAssets = new Set<string>();
const pendingImages = new Set<string>();
const pendingIcons = new Set<string>();
let wantedIconKeys = new Set<string>();
let disposed = false;
let requestToken = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let historyTimer: ReturnType<typeof setTimeout> | undefined;
let skipDebounce = false;

const hasFilters = computed(
  () => filter.value !== "all" || pinnedOnly.value || search.value.trim().length > 0,
);
const canAct = computed(() => context.value !== null);
const previewItem = computed(
  () => items.value.find((item) => item.id === selectedId.value) ?? null,
);
const previewTitle = computed(() => {
  const item = previewItem.value;
  if (!item) return "";
  const primary = item.content.primary;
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
    return [
      primary.mimeType.replace(/^image\//, "").toUpperCase(),
      primary.width > 0 && primary.height > 0 ? `${primary.width} × ${primary.height}` : "",
      formatBytes(primary.byteSize ?? 0),
    ].filter(Boolean);
  }
  if (primary.kind === "text") {
    return [`${Array.from(primary.text || item.preview).length} 字符`];
  }
  const bytes = primary.items.reduce((sum, path) => sum + (path.byteSize ?? 0), 0);
  return [`${primary.items.length} 个项目`, bytes > 0 ? formatBytes(bytes) : ""].filter(Boolean);
});
const previewSnapshotLabel = computed(() => {
  const state = previewItem.value?.snapshotState;
  if (state === "failed") return "保存失败";
  if (state === "partial") return "部分保存";
  if (state === "saving") return "保存中";
  return "";
});
const BEAUTIFY_LIMIT = 1_000_000;
const detectedFormat = computed(() => {
  const item = previewItem.value;
  if (!item || item.content.primary.kind !== "text") return null;
  const text = textOf(item);
  if (text.length > BEAUTIFY_LIMIT) return null;
  return detectTextFormat(text);
});
const detectedFormatLabel = computed(() =>
  detectedFormat.value ? formatLabel(detectedFormat.value) : "",
);
const beautified = computed(() => {
  const item = previewItem.value;
  const format = detectedFormat.value;
  if (!beautifyEnabled.value || !item || !format) return null;
  return beautifyText(textOf(item), format);
});
function selectItem(item: ClipboardHistoryItem): void {
  selectedId.value = item.id;
}
function focusProxy(): void {
  applySubInput(search.value, true);
  proxy.value?.focus();
}

function cycleFilter(delta: number): void {
  const index = filterChips.findIndex((chip) => chip.id === filter.value);
  filter.value = filterChips[(index + delta + filterChips.length) % filterChips.length]!.id;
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
  const current = context.value;
  if (!current) return;
  void sol.notification
    .show(
      { title: "剪贴板历史", body: message },
      { invocationId: current.invocationId, signal: current.signal },
    )
    .catch(() => {});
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

function requestPastePermission(): void {
  const options = callOptions();
  if (!options) return;
  void sol.host.requestOsPermission("clipboard:paste", options).catch(() => {});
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
  const query: HistoryQuery = { limit: requestLimit(limit.value) };
  const text = search.value.trim();
  if (text) query.query = text;
  const kinds = kindsForFilter(filter.value);
  if (kinds) query.kinds = kinds;
  if (pinnedOnly.value) query.pinnedOnly = true;
  if (cursor) query.cursor = cursor;
  return query;
}

function ensureSelection(): void {
  if (selectedId.value && items.value.some((item) => item.id === selectedId.value)) return;
  selectedId.value = items.value[0]?.id ?? null;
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
  for (const item of items.value) {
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
        const item = items.value.find((entry) => entry.id === itemId);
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
        const item = items.value.find((entry) => entry.id === itemId);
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
  for (const item of items.value) {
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
  for (const item of items.value) {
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
  for (let index = 0; index < queue.length; index += ICON_CONCURRENCY) {
    const chunk = queue.slice(index, index + ICON_CONCURRENCY);
    void (async () => {
      for (const [key, source] of chunk) {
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
  loading.value = true;
  loadingMore.value = false;
  try {
    const page = await sol.clipboard.history.list(buildQuery());
    trackGrants(page.items);
    if (token === requestToken) {
      items.value = page.items;
      nextCursor.value = page.nextCursor;
      ensureSelection();
      reconcileImages();
      reconcileIcons();
    }
    reconcileGrants();
  } catch (cause) {
    if (token === requestToken) notify(messageOf(cause));
  } finally {
    if (token === requestToken) {
      loading.value = false;
      loadingMore.value = false;
    }
  }
}

async function loadMore(): Promise<void> {
  if (disposed || !nextCursor.value || loading.value || loadingMore.value) return;
  const cursor = nextCursor.value;
  const token = ++requestToken;
  loadingMore.value = true;
  try {
    const page = await sol.clipboard.history.list(buildQuery(cursor));
    trackGrants(page.items);
    if (token === requestToken) {
      const known = new Set(items.value.map((item) => item.id));
      items.value = [...items.value, ...page.items.filter((item) => !known.has(item.id))];
      nextCursor.value = page.nextCursor;
      ensureSelection();
      reconcileImages();
      reconcileIcons();
    }
    reconcileGrants();
  } catch (cause) {
    if (token === requestToken) notify(messageOf(cause));
  } finally {
    if (token === requestToken) loadingMore.value = false;
  }
}

function scrollSelected(): void {
  void nextTick(() => {
    listEl.value
      ?.querySelector<HTMLElement>('[data-selected="true"]')
      ?.scrollIntoView({ block: "nearest" });
  });
}

function moveSelection(delta: number): void {
  if (!items.value.length) return;
  const currentIndex = items.value.findIndex((item) => item.id === selectedId.value);
  const nextIndex = nextSelectionIndex(currentIndex, delta, items.value.length);
  if (nextIndex < 0) return;
  selectedId.value = items.value[nextIndex]!.id;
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
  pasteNotice.value = null;
  try {
    if (!(await ensurePastePermission(options))) {
      pasteNotice.value = {
        text: "自动粘贴需要“辅助功能”权限。请在“系统设置 → 隐私与安全性 → 辅助功能”中勾选 Sol（若列表中没有，请点“+”添加 Sol.app），完成后回到 Sol 重试。若 Sol 仍在下载目录或磁盘映像中运行，请先移到「应用程序」并解除隔离。",
        permission: true,
      };
      return;
    }
    const result = await sol.clipboard.paste(item.id, options);
    // 自动粘贴失败时保留完整结果并提示手动粘贴，不静默收起固定窗口。
    if (!result.pasted) {
      const reason = result.reason?.trim();
      pasteNotice.value = {
        text: `无法自动粘贴${reason ? `：${reason}` : ""}。${
          result.clipboardRestored ? "内容已写入剪贴板，可直接手动粘贴。" : "请完成授权后重试。"
        }`,
        permission: /权限|辅助功能|accessibility/i.test(reason ?? ""),
      };
    }
    try {
      const state = await sol.window.getState(options);
      if (shouldHideAfterPaste(result, state.alwaysOnTop)) await sol.window.hide();
    } catch {
      // 窗口状态不可用时保留当前页面，避免吞掉粘贴结果。
    }
  } catch (cause) {
    pasteNotice.value = { text: messageOf(cause), permission: false };
  } finally {
    pastingId.value = null;
    void refresh();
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
    await refresh();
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
    if (selectedId.value === item.id) selectedId.value = null;
    await refresh();
    notify("已删除该条记录。");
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
  const target = event.target instanceof HTMLElement ? event.target : null;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    moveSelection(event.key === "ArrowDown" ? 1 : -1);
    return;
  }
  if (event.key === "Enter") {
    if (target !== listEl.value) return;
    event.preventDefault();
    pasteSelected();
    return;
  }
  if (event.key === "Delete") {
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
  if (primary.kind === "image") return primary.name || "图片";
  if (primary.kind === "paths") return summaryText(item);
  return textOf(item);
}

function labelOf(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  if (primary.kind === "image" && primary.name) return primary.name;
  return summaryText(item);
}

function metaOf(item: ClipboardHistoryItem): string {
  const kind = kindOf(item);
  if (kind === "image") {
    const image = imagePayloadOf(item);
    const format = image?.mimeType.split("/")[1]?.toUpperCase() ?? "";
    const dimensions =
      image && image.width > 0 && image.height > 0 ? `${image.width} × ${image.height}` : "";
    return [format, dimensions, image ? formatBytes(image.byteSize) : ""]
      .filter(Boolean)
      .join(" · ");
  }
  return kindLabel(kind);
}

function pathHint(path: PathItem): string {
  const modified = formatStamp(path.modifiedAt);
  return [formatBytes(path.byteSize), modified ? `修改于 ${modified}` : ""]
    .filter(Boolean)
    .join(" · ");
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
const unsubscribeEnter = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  const next = stripTrigger(ctx.input?.kind === "text" ? ctx.input.text : ctx.query);
  skipDebounce = next !== search.value;
  search.value = next;
  applySubInput(next, true);
  loading.value = true;
  void nextTick(focusProxy);
  void settingsReady.then(() => refresh());
});
const unsubscribeHistory = sol.clipboard.history.onChange(() => {
  if (historyTimer) clearTimeout(historyTimer);
  historyTimer = setTimeout(() => {
    historyTimer = undefined;
    void refresh();
  }, 250);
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
watch([filter, pinnedOnly], () => {
  if (searchTimer) {
    clearTimeout(searchTimer);
    searchTimer = undefined;
  }
  nextCursor.value = undefined;
  void refresh();
});

const clock = setInterval(() => {
  now.value = Date.now();
}, 30_000);

onMounted(() => {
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

onBeforeUnmount(() => {
  disposed = true;
  requestToken++;
  loadMoreObserver?.disconnect();
  unsubscribeEnter();
  unsubscribeHistory();
  unsubscribeSubInput();
  void sol.ui.setSubInput(null).catch(() => {});
  if (searchTimer) clearTimeout(searchTimer);
  if (historyTimer) clearTimeout(historyTimer);
  clearInterval(clock);
  for (const lease of leases.values()) lease.release();
  leases.clear();
  for (const lease of iconLeases.values()) {
    lease.release();
    void sol.assets.release(lease.assetId).catch(() => {});
  }
  iconLeases.clear();
  for (const id of historyAssets) void sol.assets.release(id).catch(() => {});
  historyAssets.clear();
  pendingImages.clear();
  pendingIcons.clear();
});
</script>

<template>
  <div
    class="@container/clipboard flex h-full min-w-0 flex-col bg-background text-foreground"
    @click="focusProxy"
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
    <header class="flex h-10 shrink-0 items-stretch gap-1 border-b border-border pl-3 pr-2">
      <div class="flex items-stretch gap-0.5" role="group" aria-label="筛选剪贴板类型">
        <button
          v-for="chip in filterChips"
          :key="chip.id"
          type="button"
          class="relative flex items-center px-2.5 text-xs font-medium transition-colors duration-100 focus-visible:bg-hover-background"
          :class="
            filter === chip.id ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'
          "
          :aria-pressed="filter === chip.id"
          @click="filter = chip.id"
        >
          {{ chip.label }}
          <span
            v-if="filter === chip.id"
            class="absolute inset-x-2 -bottom-px h-0.5 rounded-full bg-foreground"
            aria-hidden="true"
          ></span>
        </button>
      </div>
      <span class="my-2 ml-auto w-px bg-border" aria-hidden="true"></span>
      <button
        type="button"
        class="h-7 self-center rounded-md px-2 text-xs transition-colors duration-100 focus-visible:bg-hover-background"
        :class="
          pinnedOnly
            ? 'bg-muted font-medium text-foreground'
            : 'text-muted-foreground hover:bg-hover-background hover:text-foreground'
        "
        :aria-pressed="pinnedOnly"
        @click="pinnedOnly = !pinnedOnly"
      >
        <span class="flex items-center gap-1">
          <PhPushPin
            class="size-3.5"
            :weight="pinnedOnly ? 'fill' : 'regular'"
            aria-hidden="true"
          />
          仅收藏
        </span>
      </button>
    </header>
    <div
      v-if="pasteNotice"
      role="status"
      class="flex shrink-0 items-start gap-2 border-b border-border bg-muted/60 px-3 py-2 text-xs leading-5 text-muted-foreground"
    >
      <span class="min-w-0 flex-1">{{ pasteNotice.text }}</span>
      <button
        v-if="pasteNotice.permission"
        type="button"
        class="shrink-0 rounded px-1.5 py-0.5 font-medium text-foreground hover:bg-hover-background"
        @click="requestPastePermission"
      >
        打开系统设置
      </button>
      <button
        type="button"
        class="shrink-0 rounded px-1.5 py-0.5 hover:bg-hover-background hover:text-foreground"
        aria-label="关闭提示"
        @click="pasteNotice = null"
      >
        关闭
      </button>
    </div>
    <div class="flex min-h-0 flex-1">
      <div
        class="flex min-h-0 min-w-0 flex-1 flex-col @min-[600px]/clipboard:w-[300px] @min-[600px]/clipboard:flex-none"
      >
        <ScrollArea class="min-h-0 flex-1" aria-label="剪贴板历史列表">
          <div v-if="loading && !items.length" role="status">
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
          <div
            v-else-if="!items.length"
            class="flex min-h-full flex-col items-center justify-center gap-3 p-6 text-center"
          >
            <span class="flex size-12 items-center justify-center rounded-xl bg-muted/50">
              <PhClipboardText class="size-6 text-muted-foreground" aria-hidden="true" />
            </span>
            <p class="text-sm font-medium">
              {{ hasFilters ? "没有匹配的记录" : "暂无剪贴板历史" }}
            </p>
            <p class="max-w-xs text-xs leading-relaxed text-muted-foreground">
              {{ hasFilters ? "调整筛选或清除搜索。" : "复制内容后会出现在这里。" }}
            </p>
          </div>
          <div v-else>
            <ul
              ref="listEl"
              class="outline-none"
              tabindex="0"
              aria-label="剪贴板历史"
              @keydown="onListKeydown"
            >
              <li
                v-for="(item, index) in items"
                :key="item.id"
                class="border-border transition-colors duration-100"
                :class="[
                  index > 0 ? 'border-t' : '',
                  selectedId === item.id
                    ? 'bg-[var(--result-selected-background)]'
                    : 'hover:bg-hover-background',
                ]"
                :data-selected="selectedId === item.id ? 'true' : undefined"
              >
                <button
                  type="button"
                  class="flex w-full items-center gap-3 px-3 py-2.5 text-left outline-none disabled:cursor-not-allowed disabled:opacity-60"
                  :title="!canAct ? '尚未绑定调用，无法粘贴' : '点击预览，双击粘贴'"
                  :aria-label="`选择${kindLabel(kindOf(item))}：${labelOf(item)}`"
                  :aria-current="selectedId === item.id ? 'true' : undefined"
                  :disabled="!canAct || pastingId !== null || actionBusy !== null"
                  @click="selectItem(item)"
                  @dblclick="pasteItem(item)"
                  @focus="selectedId = item.id"
                >
                  <span
                    class="flex w-10 shrink-0 items-center justify-center text-muted-foreground"
                  >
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
                    <span class="block truncate text-[13px] leading-snug text-foreground">
                      {{ (kindOf(item) === "text" ? textOf(item) : titleOf(item)) || "空文本" }}
                    </span>
                    <span
                      class="mt-0.5 flex items-center gap-1.5 text-[11px] leading-none text-muted-foreground"
                    >
                      <span>{{ metaOf(item) }}</span>
                      <span v-if="item.pinned" class="inline-flex items-center" title="已收藏">
                        <PhPushPin
                          class="size-3 text-foreground"
                          weight="fill"
                          aria-hidden="true"
                        />
                        <span class="sr-only">已收藏</span>
                      </span>
                      <span v-if="item.snapshotState === 'saving'">保存中</span>
                    </span>
                  </span>
                  <span class="shrink-0 text-[10px] tabular-nums text-muted-foreground">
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
        class="hidden w-px shrink-0 bg-border @min-[600px]/clipboard:block"
        aria-hidden="true"
      ></div>
      <div class="hidden min-h-0 min-w-0 flex-1 flex-col @min-[600px]/clipboard:flex">
        <template v-if="previewItem">
          <div class="flex shrink-0 items-center gap-3 border-b border-border px-4 py-3">
            <span
              class="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-muted text-muted-foreground"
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
                class="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[13px] leading-snug"
              >
                <span
                  class="max-w-full truncate font-medium text-foreground"
                  :title="previewTitle"
                  >{{ previewTitle }}</span
                >
                <template v-for="(value, index) in previewValues" :key="`${index}-${value}`">
                  <span class="text-muted-foreground" aria-hidden="true">·</span>
                  <span class="text-xs text-muted-foreground">{{ value }}</span>
                </template>
                <span v-if="previewItem.pinned" class="inline-flex items-center" title="已收藏">
                  <PhPushPin class="size-3 text-foreground" weight="fill" aria-hidden="true" />
                  <span class="sr-only">已收藏</span>
                </span>
              </div>
              <div
                class="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] leading-none text-muted-foreground"
              >
                <span class="tabular-nums">{{ formatStamp(previewItem.createdAt) }}</span>
                <template v-if="previewSnapshotLabel">
                  <span aria-hidden="true">·</span>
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
                :aria-label="beautifyEnabled ? '恢复原文' : `美化 ${detectedFormatLabel}`"
                :title="beautifyEnabled ? '恢复原文' : `美化 ${detectedFormatLabel}`"
                @click="beautifyEnabled = !beautifyEnabled"
              >
                <PhMagicWand class="size-4" />
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                :aria-label="previewItem.pinned ? '取消收藏' : '收藏'"
                :title="previewItem.pinned ? '取消收藏' : '收藏'"
                :disabled="!canAct || pastingId !== null || actionBusy !== null"
                @click="previewItem && togglePin(previewItem)"
              >
                <PhPushPinSlash v-if="previewItem.pinned" class="size-4" />
                <PhPushPin v-else class="size-4" />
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
                aria-label="在资源管理器中显示"
                title="在资源管理器中显示"
                :disabled="!canAct || actionBusy !== null"
                @click="previewRevealPath && revealPath(previewRevealPath)"
              >
                <PhArrowSquareOut class="size-4" />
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
          <ScrollArea class="min-h-0 flex-1" aria-label="剪贴板条目预览" @click.stop>
            <template v-if="kindOf(previewItem) === 'text'">
              <div
                v-if="beautified?.html"
                class="sol-markdown select-text px-4 py-2.5 text-sm leading-7"
                v-html="beautified.html"
              ></div>
              <pre
                v-else-if="beautified?.code"
                class="m-0 select-text whitespace-pre-wrap break-words px-4 py-2.5 font-mono text-xs leading-relaxed text-foreground"
                >{{ beautified.code }}</pre>
              <p
                v-else
                class="select-text px-4 py-2.5 text-sm leading-7 whitespace-pre-wrap break-words text-foreground"
              >
                {{ textOf(previewItem) || "（空文本）" }}
              </p>
            </template>

            <template v-else-if="kindOf(previewItem) === 'image'">
              <div
                v-if="imageUrls[previewItem.id]"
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
                  class="shrink-0 text-[10px] text-destructive"
                  >文件已丢失</span
                >
                <span
                  v-else-if="path.availability === 'saving'"
                  class="shrink-0 text-[10px] text-muted-foreground"
                  >保存中</span
                >
                <span
                  v-else-if="path.availability === 'failed'"
                  class="shrink-0 text-[10px] text-destructive"
                  :title="path.error?.message"
                  >保存失败</span
                >
                <span
                  v-else-if="formatBytes(path.byteSize)"
                  class="shrink-0 text-[10px] tabular-nums text-muted-foreground"
                  >{{ formatBytes(path.byteSize) }}</span
                >
                <Button
                  v-if="path.availability === 'available'"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="在资源管理器中显示"
                  title="在资源管理器中显示"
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
  </div>
</template>
