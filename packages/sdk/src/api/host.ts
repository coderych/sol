import type {
  Unsubscribe,
  CallOptions,
  ThemeSnapshot,
  HostInfo,
  CapabilityStatus,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";
import { requireUi } from "../core/transport.js";

export interface HostAPI {
  getInfo(options?: CallOptions): Promise<HostInfo>;
  getCapabilities(features: string[], options?: CallOptions): Promise<CapabilityStatus[]>;
  requestOsPermission(feature: string, options?: CallOptions): Promise<CapabilityStatus>;
  onThemeChange(callback: (theme: ThemeSnapshot) => void): Unsubscribe;
  /** 仅 UI 会话可用；脚本在启动时读取 `getInfo().locale`。 */
  onLocaleChange(callback: (locale: string) => void): Unsubscribe;
}

export const host: HostAPI = {
  getInfo: (options) => call("host.getInfo", {}, options),
  getCapabilities: (features, options) => call("host.getCapabilities", { features }, options),
  requestOsPermission: (feature, options) => call("host.requestOsPermission", { feature }, options),
  onThemeChange: (callback) => {
    requireUi();
    return on("theme", callback);
  },
  onLocaleChange: (callback) => {
    requireUi();
    return on("locale", callback);
  },
};
