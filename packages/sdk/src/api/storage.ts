import type { JsonValue, CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface StorageAPI {
  get<T extends JsonValue = JsonValue>(key: string, options?: CallOptions): Promise<T | null>;
  set(key: string, value: JsonValue, options?: CallOptions): Promise<void>;
  remove(key: string, options?: CallOptions): Promise<void>;
  keys(prefix?: string, options?: CallOptions): Promise<string[]>;
  /** 插件私有文件区（~/.sol/plugin-data/<pluginId>/）中的文本文件。 */
  fileRead(key: string, options?: CallOptions): Promise<string | null>;
  fileWrite(key: string, text: string, options?: CallOptions): Promise<void>;
  fileRemove(key: string, options?: CallOptions): Promise<void>;
  fileList(prefix?: string, options?: CallOptions): Promise<string[]>;
}

export const storage: StorageAPI = {
  get: <T extends JsonValue = JsonValue>(key: string, options?: CallOptions) =>
    call<T | null>("storage.get", { key }, options),
  set: (key, value, options) => call("storage.set", { key, value }, options),
  remove: (key, options) => call("storage.remove", { key }, options),
  keys: (prefix, options) => call("storage.keys", { prefix: prefix ?? "" }, options),
  fileRead: (key, options) => call<string | null>("storage.fileRead", { key }, options),
  fileWrite: (key, text, options) => call("storage.fileWrite", { key, text }, options),
  fileRemove: (key, options) => call("storage.fileRemove", { key }, options),
  fileList: (prefix, options) => call("storage.fileList", { prefix: prefix ?? "" }, options),
};
