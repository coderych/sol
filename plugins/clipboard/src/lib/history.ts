import type { ClipboardHistoryItem, HistoryQuery } from "@sol/sdk";

export type HistoryKind = "text" | "image" | "file" | "folder";
export type HistoryFilter = "all" | HistoryKind;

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

function collapse(value: string): string {
  return value.replace(/\s+/g, " ").trim();
}

export function summaryText(item: ClipboardHistoryItem): string {
  const primary = item.content.primary;
  if (primary.kind === "image") {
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
  return collapse(item.preview) || collapse(primary.text) || "空文本";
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

export function normalizeLimit(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return FALLBACK_LIMIT;
  return Math.min(MAX_LIMIT, Math.max(MIN_LIMIT, Math.trunc(value)));
}

export function requestLimit(limit: number): number {
  return Math.min(normalizeLimit(limit), HOST_PAGE_LIMIT);
}

export function shouldHideAfterPaste(
  result: { pasted: boolean; clipboardRestored: boolean },
  pinned: boolean,
): boolean {
  // 自动粘贴成功是唯一成功标志；内容已写入剪贴板但粘贴失败时保留窗口并提示手动粘贴。
  return result.pasted && !pinned;
}
