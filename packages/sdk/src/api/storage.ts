import type { JsonValue, CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

/** 存储同步作用域：global 跨设备同步，device 仅当前设备同步，local 仅本地不同步。 */
export type StorageScope = "global" | "device" | "local";

export interface StorageOptions extends CallOptions {
  scope?: StorageScope;
}

function withScope(params: Record<string, unknown>, options?: StorageOptions) {
  return options?.scope ? { ...params, scope: options.scope } : params;
}

export interface StorageAPI {
  get<T extends JsonValue = JsonValue>(key: string, options?: StorageOptions): Promise<T | null>;
  set(key: string, value: JsonValue, options?: StorageOptions): Promise<void>;
  remove(key: string, options?: StorageOptions): Promise<void>;
  keys(prefix?: string, options?: StorageOptions): Promise<string[]>;
  /** 插件私有文件区（global: data/files, device: data/device-files, local: data/local-files）中的文本文件。 */
  fileRead(key: string, options?: StorageOptions): Promise<string | null>;
  fileWrite(key: string, text: string, options?: StorageOptions): Promise<void>;
  fileRemove(key: string, options?: StorageOptions): Promise<void>;
  fileList(prefix?: string, options?: StorageOptions): Promise<string[]>;
}

export const storage: StorageAPI = {
  get: <T extends JsonValue = JsonValue>(key: string, options?: StorageOptions) =>
    call<T | null>("storage.get", withScope({ key }, options), options),
  set: (key, value, options) => call("storage.set", withScope({ key, value }, options), options),
  remove: (key, options) => call("storage.remove", withScope({ key }, options), options),
  keys: (prefix, options) =>
    call("storage.keys", withScope({ prefix: prefix ?? "" }, options), options),
  fileRead: (key, options) =>
    call<string | null>("storage.fileRead", withScope({ key }, options), options),
  fileWrite: (key, text, options) =>
    call("storage.fileWrite", withScope({ key, text }, options), options),
  fileRemove: (key, options) => call("storage.fileRemove", withScope({ key }, options), options),
  fileList: (prefix, options) =>
    call("storage.fileList", withScope({ prefix: prefix ?? "" }, options), options),
};
