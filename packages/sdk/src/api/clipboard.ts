import type {
  Unsubscribe,
  CallOptions,
  PathItem,
  ClipboardContent,
  ClipboardHistoryItem,
  HistoryQuery,
  HistoryPage,
  PasteResult,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";

export interface ClipboardAPI {
  read(options?: CallOptions): Promise<ClipboardContent | null>;
  write(content: ClipboardContent, options?: CallOptions): Promise<void>;
  writeText(text: string, options?: CallOptions): Promise<void>;
  writeImage(assetId: string, options?: CallOptions): Promise<void>;
  writePaths(items: PathItem[], options?: CallOptions): Promise<void>;
  writeAsset(assetId: string, fileName?: string, options?: CallOptions): Promise<void>;
  onChange(callback: () => void): Unsubscribe;
  paste(itemId: string, options?: CallOptions): Promise<PasteResult>;
  /** 写入文本并模拟粘贴到原应用；内容不进入剪贴板历史。 */
  pasteText(text: string, options?: CallOptions): Promise<PasteResult>;
  /** 写入图片并模拟粘贴到原应用；内容不进入剪贴板历史。 */
  pasteImage(assetId: string, options?: CallOptions): Promise<PasteResult>;
  history: {
    list(query?: HistoryQuery, options?: CallOptions): Promise<HistoryPage>;
    get(itemId: string, options?: CallOptions): Promise<ClipboardHistoryItem | null>;
    remove(itemIds: string[], options?: CallOptions): Promise<void>;
    pin(itemId: string, pinned: boolean, options?: CallOptions): Promise<void>;
    onChange(callback: () => void): Unsubscribe;
  };
}

export const clipboard: ClipboardAPI = {
  read: (options) => call("clipboard.read", {}, options),
  write: (content, options) => call("clipboard.write", { content }, options),
  writeText: (text, options) => call("clipboard.writeText", { text }, options),
  writeImage: (assetId, options) => call("clipboard.writeImage", { assetId }, options),
  writePaths: (items, options) => call("clipboard.writePaths", { items }, options),
  writeAsset: (assetId, fileName, options) =>
    call("clipboard.writeAsset", { assetId, ...(fileName ? { fileName } : {}) }, options),
  onChange: (callback) => on("clipboard", callback),
  paste: (itemId, options) => call("clipboard.paste", { itemId }, options),
  pasteText: (text, options) => call("clipboard.pasteText", { text }, options),
  pasteImage: (assetId, options) => call("clipboard.pasteImage", { assetId }, options),
  history: {
    list: (query, options) => call("clipboard.history.list", { query: query ?? {} }, options),
    get: (itemId, options) => call("clipboard.history.get", { itemId }, options),
    remove: (itemIds, options) => call("clipboard.history.remove", { itemIds }, options),
    pin: (itemId, pinned, options) => call("clipboard.history.pin", { itemId, pinned }, options),
    onChange: (callback) => on("clipboard-history", callback),
  },
};
