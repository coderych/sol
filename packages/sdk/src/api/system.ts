import type { CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface SystemAPI {
  run(action: "lock" | "sleep" | "empty-recycle-bin", options?: CallOptions): Promise<void>;
  openUrl(url: string, options?: CallOptions): Promise<void>;
}

export const system: SystemAPI = {
  run: (action, options) => call("system.run", { action }, options),
  openUrl: (url, options) => call("system.openUrl", { url }, options),
};
