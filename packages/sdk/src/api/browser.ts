import type { CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface BrowserAPI {
  open(url: string, options?: CallOptions): Promise<void>;
}

export const browser: BrowserAPI = {
  open: (url, options) => call("browser.open", { url }, options),
};
