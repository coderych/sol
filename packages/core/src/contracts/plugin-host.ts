import type {
  CommandDescriptor,
  CommandMatchRule,
  PluginMarketSource,
  HostErrorPayload,
} from "./index";
import type {
  ChromeMode,
  HeaderMode,
  InputPayload,
  JsonObject,
  JsonValue,
  SettingsSnapshot,
  SubInputOptions,
  WindowInsets,
} from "./plugin";

/** 仅宿主启动入口使用；图片经宿主句柄转授，插件收到正式 ImageInput。 */
export type PluginLauncherInput =
  | Exclude<InputPayload, { kind: "image" }>
  | { kind: "image"; pathToken: string };

export interface PluginCommand extends CommandDescriptor {
  pluginId: string;
  type: "script" | "ui";
  variantId: string | null;
  /** 当前指令是否具有可最小化的独立窗口形态。 */
  minimizable?: boolean;
  suggest?: boolean;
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
  settings?: boolean;
  escapeEnabled?: boolean;
  behaviorAvailability: PluginBehaviorAvailability;
  subInput: SubInputOptions | null;
  header?: HeaderMode;
  chrome?: ChromeMode;
  title?: string;
  alwaysOnTop?: boolean;
  transparent?: boolean;
  ignoreCursorEvents?: boolean;
  insets?: WindowInsets;
  width?: number;
  height?: number;
  /** 清单声明窗口居中：嵌入外壳据此把主窗口垂直居中。 */
  center?: boolean;
  /** 开发预览插件；图标显示 DEV 徽标。 */
  development?: boolean;
}
export type SettingsFieldType =
  | "input"
  | "number"
  | "integer"
  | "boolean"
  | "select"
  | "password"
  | "list"
  | "object";

export type LocalizedText = string | Record<string, string>;

export interface SettingsSelectOption {
  label: LocalizedText;
  value: string;
}

export interface SettingsFieldGroup {
  title?: LocalizedText;
  fields: SettingsField[];
}

export type SettingsFieldLayout = "inline" | "vertical";

export interface SettingsField {
  key: string;
  type: SettingsFieldType;
  label?: LocalizedText;
  description?: LocalizedText;
  span?: number;
  layout?: SettingsFieldLayout;
  hidden?: boolean;
  required?: boolean;
  value?: JsonValue;
  minLength?: number;
  maxLength?: number;
  min?: number;
  max?: number;
  step?: number;
  options?: SettingsSelectOption[];
  maxItems?: number;
  addLabel?: LocalizedText;
  item?: SettingsFieldGroup;
  fields?: SettingsField[];
}

export type SettingsLanguages = Record<string, Record<string, string>>;

export interface SettingsForm {
  fields: SettingsField[];
  languages?: SettingsLanguages;
}

export interface PluginSummary {
  id: string;
  name: string;
  version: string;
  description: string | null;
  changelog?: string | null;
  enabled: boolean;
  permissions: string[];
  iconUrl: string;
  source?: string | null;
  behaviorAvailability: PluginBehaviorAvailability;
  commands: PluginCommand[];
  settingsForm: SettingsForm;
  settings: SettingsSnapshot<JsonObject>;
  settingsError?: string | null;
  uninstallPending?: { removeData: boolean; error: string };
  incompatible?: { required: string; current: string; message: string };
  broken?: { code: string; message: string; installedVersion: string };
  settingsEntry: string | null;
  http?: { scopes: PluginHttpScope[]; authorized: boolean; error: string | null } | null;
  /** 存在已显示的 ui 会话（含隐藏/最小化的分离窗口）。 */
  running?: boolean;
  /** 最近一次运行时间（毫秒），从未运行时为空。 */
  lastUsedAt?: number | null;
  /** 由开发者工具注册的本地工程；普通安装为空。 */
  development?: PluginDevelopmentInfo | null;
}
export interface PluginDevelopmentInfo {
  root: string;
  origin: string | null;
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
  icon?: string | null;
  permissions: string[];
  scopes: JsonObject | null;
  commands?: { id: string; name: string }[];
  digest: string;
  source?: PluginMarketSource | null;
}

export interface PluginMarketCommand {
  id: string;
  name: string;
  type: "script" | "ui";
  iconUrl?: string | null;
  matches?: CommandMatchRule[];
}

export interface PluginMarketOffer {
  offerId: string;
  sourceId: string;
  version: string;
  url: string;
  sha256: string;
  changelog?: string | null;
  /** 上架/更新时间（毫秒），市场未提供时为空。 */
  publishedAt?: number | null;
  commands?: PluginMarketCommand[];
  permissions?: string[];
  httpScopes?: PluginHttpScope[];
}
export interface PluginMarketEntry {
  id: string;
  name: string;
  description: string | null;
  version: string;
  icon?: string | null;
  /** 所有报价中最新的上架/更新时间（毫秒）。 */
  publishedAt?: number | null;
  offers: PluginMarketOffer[];
}
export interface PluginMarketSnapshot {
  sources: {
    sourceId: string;
    refreshedAt: number | null;
    error: HostErrorPayload | null;
    incompatible: number;
  }[];
  plugins: PluginMarketEntry[];
}
