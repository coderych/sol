import type { ClipboardHistoryItem, HistoryQuery, PathItem } from "@sol/sdk";

export type HistoryKind = "text" | "image" | "file" | "folder";
export type HistoryFilter = "all" | HistoryKind;
export type TimeFilter = "all" | "1h" | "today" | "yesterday" | "7d" | "30d" | "custom";

export interface TimeRange {
  start?: number;
  end?: number;
}

export const TIME_FILTER_OPTIONS: {
  id: Exclude<TimeFilter, "custom">;
  label: string;
  shortLabel: string;
}[] = [
  { id: "all", label: "全部时间", shortLabel: "时间" },
  { id: "1h", label: "最近 1 小时", shortLabel: "1 小时内" },
  { id: "today", label: "今天", shortLabel: "今天" },
  { id: "yesterday", label: "昨天", shortLabel: "昨天" },
  { id: "7d", label: "最近 7 天", shortLabel: "7 天内" },
  { id: "30d", label: "最近 30 天", shortLabel: "30 天内" },
];

const FILTER_KINDS: Record<HistoryFilter, HistoryKind[] | undefined> = {
  all: undefined,
  text: ["text"],
  image: ["image"],
  file: ["file"],
  folder: ["folder"],
};

const KIND_LABELS: Record<HistoryKind, string> = {
  text: "文本",
  image: "图片",
  file: "文件",
  folder: "目录",
};

const FALLBACK_LIMIT = 60;
const MIN_LIMIT = 10;
const MAX_LIMIT = 200;
// history.list 宿主单页上限为 100，设置允许到 200 时继续使用分页。
const HOST_PAGE_LIMIT = 100;

export function kindOf(item: ClipboardHistoryItem): HistoryKind {
  const primary = item.content.primary;
  if (primary.kind === "image") return "image";
  if (primary.kind === "paths") {
    return primary.items[0]?.kind === "folder" ? "folder" : "file";
  }
  return "text";
}

export function imagePathsOf(item: ClipboardHistoryItem): PathItem[] {
  if (item.content.primary.kind !== "image") return [];
  const paths = item.content.alternatives.find((payload) => payload.kind === "paths");
  return paths?.kind === "paths" && paths.items.length > 1 ? paths.items : [];
}

/** 宿主列表为条目授予会话访问的资产：图片与文件快照副本。 */
export function historyAssetIds(item: ClipboardHistoryItem): string[] {
  const ids = new Set<string>();
  for (const payload of [item.content.primary, ...item.content.alternatives]) {
    if (payload.kind === "image") {
      ids.add(payload.assetId);
    } else if (payload.kind === "paths") {
      for (const path of payload.items) {
        if (path.snapshotAssetId) ids.add(path.snapshotAssetId);
      }
    }
  }
  return [...ids];
}

/** 键盘导航在首尾停留而不环绕；尚未选中时从第一项开始。 */
export function nextSelectionIndex(currentIndex: number, delta: number, length: number): number {
  if (length <= 0) return -1;
  if (currentIndex < 0) return 0;
  return Math.min(length - 1, Math.max(0, currentIndex + delta));
}

const IMAGE_EXTENSIONS: Record<string, string> = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
  "image/bmp": "bmp",
};

export function imageExportName(createdAt: number, mimeType: string): string {
  const date = new Date(Number.isFinite(createdAt) && createdAt > 0 ? createdAt : Date.now());
  const stamp = `${date.getFullYear()}${pad(date.getMonth() + 1)}${pad(date.getDate())}-${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}`;
  return `剪贴板图片-${stamp}.${IMAGE_EXTENSIONS[mimeType] ?? "png"}`;
}

/** 供系统文件类型图标解析使用；位图没有原始文件名，按 MIME 推断扩展名。 */
export function imageTypeName(mimeType: string): string {
  return `image.${IMAGE_EXTENSIONS[mimeType] ?? "png"}`;
}

export function formatBytes(bytes?: number): string {
  if (typeof bytes !== "number" || !Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const rounded = Math.round(value * 10) / 10;
  return `${Number.isInteger(rounded) ? rounded : rounded.toFixed(1)} ${units[unit]}`;
}

export function formatStamp(value?: number): string {
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) return "";
  const date = new Date(value);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** 系统图标按扩展名缓存；没有扩展名时共用通用文件图标。 */
export function iconKeyForName(name: string): string {
  const base = name.split(/[\\/]/).at(-1) ?? name;
  const extension = base.includes(".") ? base.split(".").at(-1)!.toLowerCase() : "";
  return `type:${extension || "generic"}`;
}

export function kindLabel(kind: HistoryKind): string {
  return KIND_LABELS[kind];
}

export function kindsForFilter(filter: HistoryFilter): HistoryQuery["kinds"] {
  const kinds = FILTER_KINDS[filter];
  return kinds ? [...kinds] : undefined;
}

export function historyQuery(
  limit: number,
  filter: HistoryFilter,
  pinned: boolean,
  search: string,
  cursor?: string,
): HistoryQuery {
  const query: HistoryQuery = { limit: requestLimit(limit) };
  const kinds = kindsForFilter(filter);
  if (kinds) query.kinds = kinds;
  if (pinned) query.pinnedOnly = true;
  if (search.trim()) query.query = search.trim();
  if (cursor) query.cursor = cursor;
  return query;
}

function collapse(value: string): string {
  return value.replace(/\s+/g, " ").trim();
}

export function summaryText(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  if (primary.kind === "image") {
    const paths = imagePathsOf(item);
    if (paths.length) return `${paths.length} 张图片`;
    return primary.width > 0 && primary.height > 0
      ? `${primary.width} × ${primary.height}`
      : "图片";
  }
  if (primary.kind === "paths") {
    const count = primary.items.length;
    if (count === 0) return "0 个项目";
    if (primary.items.every((path) => path.kind === "file")) return `${count} 个文件`;
    if (primary.items.every((path) => path.kind === "folder")) return `${count} 个目录`;
    return `${count} 个项目`;
  }
  if (primary.kind === "text") {
    return collapse(item.preview) || collapse(primary.text) || "空文本";
  }
  return collapse(item.preview) || "空内容";
}

function pad(value: number): string {
  return value.toString().padStart(2, "0");
}

export function formatAgo(createdAt: number, now: number = Date.now()): string {
  if (!Number.isFinite(createdAt) || !Number.isFinite(now)) return "";
  const seconds = Math.floor(Math.max(0, now - createdAt) / 1000);
  if (seconds < 60) return "刚刚";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} 天前`;
  const date = new Date(createdAt);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function matchesKind(item: ClipboardHistoryItem, filter: HistoryFilter): boolean {
  return filter === "all" || kindOf(item) === filter;
}

export function matchesPinned(item: ClipboardHistoryItem, pinnedOnly: boolean): boolean {
  return !pinnedOnly || item.pinned;
}

export function timeFilterCutoff(filter: TimeFilter, now: number = Date.now()): number | null {
  return resolveTimeRange(filter, undefined, now).start ?? null;
}

export function resolveTimeRange(
  filter: TimeFilter,
  custom?: TimeRange,
  now: number = Date.now(),
): TimeRange {
  if (filter === "all") return {};
  if (filter === "custom") return custom ?? {};
  if (filter === "1h") return { start: now - 60 * 60 * 1000 };
  if (filter === "today") {
    const start = new Date(now);
    start.setHours(0, 0, 0, 0);
    return { start: start.getTime() };
  }
  if (filter === "yesterday") {
    const end = new Date(now);
    end.setHours(0, 0, 0, 0);
    const start = new Date(end.getTime());
    start.setDate(start.getDate() - 1);
    return { start: start.getTime(), end: end.getTime() - 1 };
  }
  if (filter === "7d") return { start: now - 7 * 24 * 60 * 60 * 1000 };
  if (filter === "30d") return { start: now - 30 * 24 * 60 * 60 * 1000 };
  return {};
}

export function matchesTimeRange(item: ClipboardHistoryItem, range: TimeRange): boolean {
  if (range.start !== undefined && item.createdAt < range.start) return false;
  if (range.end !== undefined && item.createdAt > range.end) return false;
  return true;
}

export function matchesTimeFilter(
  item: ClipboardHistoryItem,
  filter: TimeFilter,
  now: number = Date.now(),
  custom?: TimeRange,
): boolean {
  return matchesTimeRange(item, resolveTimeRange(filter, custom, now));
}

export function toDateInputValue(timestamp: number): string {
  const date = new Date(timestamp);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function parseDateTimeRange(
  startDate: string,
  startTime: string,
  endDate: string,
  endTime: string,
): TimeRange {
  let start: number | undefined;
  let end: number | undefined;
  if (startDate) {
    const [y, m, d] = startDate.split("-").map(Number);
    const [hh, mm] = (startTime || "00:00").split(":").map(Number);
    if (y && m && d) {
      start = new Date(y, m - 1, d, hh || 0, mm || 0, 0, 0).getTime();
    }
  }
  if (endDate) {
    const [y, m, d] = endDate.split("-").map(Number);
    const [hh, mm] = (endTime || "23:59").split(":").map(Number);
    if (y && m && d) {
      end = new Date(
        y,
        m - 1,
        d,
        Number.isFinite(hh) ? hh : 23,
        Number.isFinite(mm) ? mm : 59,
        59,
        999,
      ).getTime();
    }
  }
  if (start !== undefined && end !== undefined && start > end) {
    return { start: end, end: start };
  }
  return { start, end };
}

export function formatCustomRangeLabel(startDate: string, endDate: string): string {
  const short = (s: string) => (s.length >= 10 ? s.slice(5).replace("-", "/") : s);
  if (startDate && endDate) {
    if (startDate === endDate) return short(startDate);
    return `${short(startDate)}-${short(endDate)}`;
  }
  if (startDate) return `${short(startDate)} 起`;
  if (endDate) return `至 ${short(endDate)}`;
  return "自定义";
}

export function normalizeLimit(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return FALLBACK_LIMIT;
  return Math.min(MAX_LIMIT, Math.max(MIN_LIMIT, Math.trunc(value)));
}

export function requestLimit(limit: number): number {
  return Math.min(normalizeLimit(limit), HOST_PAGE_LIMIT);
}

export function shouldHideAfterPaste(
  result: { pasted: boolean; clipboardRestored: boolean; reason?: string },
  pinned: boolean,
): boolean {
  // 没有可用目标但内容已写入剪贴板时按复制成功处理；真实粘贴失败仍保留窗口。
  return (result.pasted || (result.clipboardRestored && !result.reason?.trim())) && !pinned;
}

export function pasteFeedback(result: {
  pasted: boolean;
  clipboardRestored: boolean;
  reason?: string;
}): { message: string; tone: "success" | "error" } | null {
  if (result.pasted) return null;
  const reason = result.reason
    ?.trim()
    .replace(/^[A-Z][A-Z0-9_]+:\s*/, "")
    .trim();
  if (!reason && result.clipboardRestored) {
    return { message: "已复制到剪贴板", tone: "success" };
  }
  if (!reason) {
    return { message: "无法自动粘贴，请重试。", tone: "error" };
  }
  return {
    message: result.clipboardRestored
      ? `${reason.replace(/[。.]$/, "")}。内容已复制，可直接手动粘贴。`
      : `${reason.replace(/[。.]$/, "")}。`,
    tone: "error",
  };
}
