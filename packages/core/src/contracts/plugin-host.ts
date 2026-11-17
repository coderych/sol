import type {
  CommandDescriptor,
  CommandMatchRule,
  PluginMarketSource,
  HostErrorPayload,
} from "./index";
import type { InputPayload, JsonObject, SettingsSnapshot, SubInputOptions } from "./plugin";

/** 仅宿主启动入口使用；图片经宿主句柄转授，插件收到正式 ImageInput。 */
export type PluginLauncherInput =
  | Exclude<InputPayload, { kind: "image" }>
  | { kind: "image"; pathToken: string };

export interface PluginCommand extends CommandDescriptor {
  pluginId: string;
  type: "script" | "ui";
  role: "text-search" | null;
  variantId: string | null;
  matches?: CommandMatchRule[];
}
export interface PluginBehaviorAvailability {
  autoDetach: boolean;
  launchAtStartup: boolean;
}
export interface PluginSessionInfo {
  sessionId: string;
  pluginId: string;
  name: string;
  iconUrl: string;
  presentation: "embedded" | "detached" | "overlay" | "settings";
  detachable: boolean;
  attachable?: boolean;
  escapeEnabled?: boolean;
  behaviorAvailability: PluginBehaviorAvailability;
  subInput: SubInputOptions | null;
}
export interface PluginSummary {
  id: string;
  name: string;
  version: string;
  description: string | null;
  enabled: boolean;
  permissions: string[];
  iconUrl: string;
  official: boolean;
  source?: string | null;
  behaviorAvailability: PluginBehaviorAvailability;
  commands: PluginCommand[];
  settingsSchema: JsonObject;
  settings: SettingsSnapshot<JsonObject>;
  settingsError?: string | null;
  uninstallPending?: { removeData: boolean; error: string };
  settingsEntry: string | null;
  http?: { scopes: PluginHttpScope[]; authorized: boolean; error: string | null } | null;
}
export interface PluginHttpScope {
  origin: string | null;
  originSetting?: string;
  paths: string[];
}
export interface PluginInstallDraft {
  token: string;
  id: string;
  name: string;
  version: string;
  permissions: string[];
  scopes: JsonObject | null;
  digest: string;
  source?: PluginMarketSource | null;
}

export interface PluginMarketOffer {
  offerId: string;
  sourceId: string;
  version: string;
  url: string;
  sha256: string;
}
export interface PluginMarketEntry {
  id: string;
  name: string;
  description: string | null;
  version: string;
  offers: PluginMarketOffer[];
}
export interface PluginMarketSnapshot {
  sources: { sourceId: string; refreshedAt: number | null; error: HostErrorPayload | null }[];
  plugins: PluginMarketEntry[];
}
