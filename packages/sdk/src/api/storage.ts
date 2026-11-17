import type { JsonValue, CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface StorageAPI {
  get<T extends JsonValue = JsonValue>(key: string, options?: CallOptions): Promise<T | null>;
  set(key: string, value: JsonValue, options?: CallOptions): Promise<void>;
  remove(key: string, options?: CallOptions): Promise<void>;
  keys(prefix?: string, options?: CallOptions): Promise<string[]>;
}

export const storage: StorageAPI = {
  get: <T extends JsonValue = JsonValue>(key: string, options?: CallOptions) =>
    call<T | null>("storage.get", { key }, options),
  set: (key, value, options) => call("storage.set", { key, value }, options),
  remove: (key, options) => call("storage.remove", { key }, options),
  keys: (prefix, options) => call("storage.keys", { prefix: prefix ?? "" }, options),
};
