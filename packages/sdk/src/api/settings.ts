import type {
  JsonObject,
  Unsubscribe,
  CallOptions,
  SettingsSnapshot,
  SettingsWriteOptions,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";

export interface SettingsAPI {
  get<T extends JsonObject = JsonObject>(options?: CallOptions): Promise<SettingsSnapshot<T>>;
  set<T extends JsonObject>(values: T, options: SettingsWriteOptions): Promise<SettingsSnapshot<T>>;
  reset(options: SettingsWriteOptions): Promise<SettingsSnapshot<JsonObject>>;
  onChange<T extends JsonObject = JsonObject>(
    callback: (snapshot: SettingsSnapshot<T>) => void,
  ): Unsubscribe;
  hasSecret(field: string, options?: CallOptions): Promise<boolean>;
  setSecret(field: string, value: string, options?: CallOptions): Promise<void>;
  getSecret(field: string, options?: CallOptions): Promise<string | null>;
  removeSecret(field: string, options?: CallOptions): Promise<void>;
}

export const settings: SettingsAPI = {
  get: <T extends JsonObject = JsonObject>(options?: CallOptions) =>
    call<SettingsSnapshot<T>>("settings.get", {}, options),
  set: <T extends JsonObject>(values: T, options: SettingsWriteOptions) =>
    call<SettingsSnapshot<T>>(
      "settings.set",
      { values, expectedRevision: options.expectedRevision },
      options,
    ),
  reset: (options) =>
    call("settings.reset", { expectedRevision: options.expectedRevision }, options),
  onChange: <T extends JsonObject = JsonObject>(
    callback: (snapshot: SettingsSnapshot<T>) => void,
  ) => on("settings", callback),
  hasSecret: (field, options) => call("settings.hasSecret", { field }, options),
  getSecret: (field, options) => call("settings.getSecret", { field }, options),
  setSecret: (field, value, options) => call("settings.setSecret", { field, value }, options),
  removeSecret: (field, options) => call("settings.removeSecret", { field }, options),
};
