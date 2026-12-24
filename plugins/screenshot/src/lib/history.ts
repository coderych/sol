import { sol, type CallOptions, type JsonValue } from "@sol/sdk";

export interface ScreenshotHistoryItem {
  id: string;
  width: number;
  height: number;
  byteSize: number;
  storedBytes?: number;
  createdAt: number;
}

const INDEX_KEY = "screenshot_history";
const MAX_HISTORY = 50;
// 预留空间给元数据与其他插件键，避免触及 64 MiB 插件存储上限。
const MAX_HISTORY_BYTES = 48 * 1024 * 1024;

function fileKey(id: string): string {
  return `history/${id}.txt`;
}

function estimateStoredBytes(item: ScreenshotHistoryItem): number {
  return item.storedBytes ?? Math.ceil(item.byteSize * 1.37);
}

function localOpts(options?: CallOptions) {
  return { ...options, scope: "local" as const };
}

export async function loadScreenshotHistory(
  options?: CallOptions,
): Promise<ScreenshotHistoryItem[]> {
  const raw = await sol.storage.get(INDEX_KEY, localOpts(options));
  return Array.isArray(raw) ? (raw as unknown as ScreenshotHistoryItem[]) : [];
}

export async function loadScreenshotDataUrl(
  id: string,
  options?: CallOptions,
): Promise<string | null> {
  return sol.storage.fileRead(fileKey(id), localOpts(options));
}

export async function saveScreenshotHistory(
  dataUrl: string,
  width: number,
  height: number,
  byteSize: number,
  options?: CallOptions,
): Promise<void> {
  const id = `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
  const storedBytes = dataUrl.length;
  const existing = await loadScreenshotHistory(options);

  // 先按条数和总字节预算淘汰旧记录并物理删除文件，再写入新截图，避免触发 QUOTA_EXCEEDED。
  const kept: ScreenshotHistoryItem[] = [];
  const toEvict: ScreenshotHistoryItem[] = [];
  let totalBytes = storedBytes;
  for (const item of existing) {
    const itemBytes = estimateStoredBytes(item);
    if (kept.length < MAX_HISTORY - 1 && totalBytes + itemBytes <= MAX_HISTORY_BYTES) {
      kept.push(item);
      totalBytes += itemBytes;
    } else {
      toEvict.push(item);
    }
  }
  for (const item of toEvict) {
    await sol.storage.fileRemove(fileKey(item.id), localOpts(options)).catch(() => {});
  }

  // 若存储中仍有其他数据导致本次写入超出配额，继续逐条淘汰最旧历史并重试。
  for (;;) {
    try {
      await sol.storage.fileWrite(fileKey(id), dataUrl, localOpts(options));
      break;
    } catch (cause) {
      const oldest = kept.pop();
      if (!oldest) throw cause;
      await sol.storage.fileRemove(fileKey(oldest.id), localOpts(options)).catch(() => {});
    }
  }

  const next: ScreenshotHistoryItem[] = [
    { id, width, height, byteSize, storedBytes, createdAt: Date.now() },
    ...kept,
  ];
  await sol.storage.set(INDEX_KEY, next as unknown as JsonValue, localOpts(options));
}

export async function deleteScreenshotHistory(id: string, options?: CallOptions): Promise<void> {
  const existing = await loadScreenshotHistory(options);
  const next = existing.filter((item) => item.id !== id);
  await sol.storage.set(INDEX_KEY, next as unknown as JsonValue, localOpts(options));
  await sol.storage.fileRemove(fileKey(id), localOpts(options)).catch(() => {});
}

export async function clearScreenshotHistory(options?: CallOptions): Promise<void> {
  const existing = await loadScreenshotHistory(options);
  await sol.storage.set(INDEX_KEY, [], localOpts(options));
  for (const item of existing) {
    void sol.storage.fileRemove(fileKey(item.id), localOpts(options)).catch(() => {});
  }
}

export function dataUrlToBytes(dataUrl: string): Uint8Array {
  const comma = dataUrl.indexOf(",");
  const base64 = comma >= 0 ? dataUrl.slice(comma + 1) : dataUrl;
  const bin = atob(base64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}
