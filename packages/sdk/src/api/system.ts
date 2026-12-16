import type {
  BrowserTabInfo,
  CallOptions,
  PathItem,
  SystemPathName,
  WindowTarget,
} from "@sol/core";
import { call } from "../core/bridge.js";

export interface SystemAPI {
  run(action: "lock" | "sleep" | "empty-recycle-bin", options?: CallOptions): Promise<void>;
  openUrl(url: string, options?: CallOptions): Promise<void>;
  getPath(name: SystemPathName, options?: CallOptions): Promise<string>;
  beep(options?: CallOptions): Promise<void>;
  getActiveWindow(options?: CallOptions): Promise<WindowTarget | null>;
  getCurrentFolderPath(options?: CallOptions): Promise<PathItem | null>;
  getCurrentBrowserUrl(options?: CallOptions): Promise<BrowserTabInfo | null>;
}

export const system: SystemAPI = {
  run: (action, options) => call("system.run", { action }, options),
  openUrl: (url, options) => call("system.openUrl", { url }, options),
  getPath: (name, options) => call("system.getPath", { name }, options),
  beep: (options) => call("system.beep", {}, options),
  getActiveWindow: (options) => call("system.getActiveWindow", {}, options),
  getCurrentFolderPath: (options) => call("system.getCurrentFolderPath", {}, options),
  getCurrentBrowserUrl: (options) => call("system.getCurrentBrowserUrl", {}, options),
};
