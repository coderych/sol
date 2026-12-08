/** 错误码常量，前端与 Rust 宿主共用以区分可恢复错误。 */
export const HOST_ERROR_CODES = {
  settingsConflict: "settings_conflict",
  settingsInvalid: "settings_invalid",
  settingsIo: "settings_io",
  hotkeyConflict: "hotkey_conflict",
  autostartFailed: "autostart_failed",
  appNotFound: "app_not_found",
  appLaunchFailed: "app_launch_failed",
  windowFailed: "window_failed",
  clipboardUnavailable: "clipboard_unavailable",
  diagnosticsFailed: "diagnostics_failed",
} as const;

export type HostErrorCode = (typeof HOST_ERROR_CODES)[keyof typeof HOST_ERROR_CODES];

/** Rust 命令返回给前端的可序列化错误。 */
export interface HostErrorPayload {
  code: string;
  message: string;
  detail?: string | null;
}

export type AppSource = "start-menu" | "app-paths" | "app-bundle" | "store" | "host";

/** 一个可启动应用条目，id 在目标不变时保持稳定。 */
export interface AppEntry {
  id: string;
  name: string;
  target: string;
  args: string;
  workingDir: string | null;
  iconTarget: string | null;
  source: AppSource;
}

/** Rust 应用索引快照；扫描在后台线程进行。 */
export interface AppIndexSnapshot {
  count: number;
  apps: AppEntry[];
  indexing: boolean;
  revision: number;
  scannedAt: number | null;
  error: string | null;
}

export type AppMatchKind =
  | "exact"
  | "prefix"
  | "pinyin"
  | "word"
  | "substring"
  | "fuzzy"
  | "compact"
  | "target";

/** 胜出字段的原始文本；拼音和路径命中不强行高亮名称。 */
export interface SearchHighlight {
  field: "title" | "keyword";
  text: string;
  kind: AppMatchKind;
}

/** 应用检索命中项；score 仅供排序，不进入执行参数。 */
export interface AppSearchHit {
  app: AppEntry;
  kind: AppMatchKind;
  score: number;
  highlight?: SearchHighlight;
}

export type ThemeMode = "system" | "light" | "dark";
export type Language = "zh-CN" | "en-US";
export type BlurPolicy = "always" | "never" | "delay";
export type WindowPosition = "cursor" | "primary" | "lastActive" | "remember";
export type AutoPasteSeconds = 0 | 1 | 3 | 5 | 10;
export type ReturnToSearch = "immediate" | "30s" | "1m" | "3m" | "5m" | "10m" | "never";
export type ClearSearchIdle = "onShow" | "immediate" | "1m" | "2m" | "3m" | "5m" | "10m" | "never";
export type DisplayMode = "list" | "aggregate";
export type LogLevel = "error" | "warn" | "info" | "debug";

/** 快捷中心目标；command/target 由宿主路由执行，不接受任意 shell。 */
export type QuickActionKind =
  | "show"
  | "settings"
  | "command"
  | "toggle-display"
  | "search"
  | "app"
  | "file"
  | "directory";

export interface QuickAction {
  id: string;
  accelerator: string;
  kind: QuickActionKind;
  commandId: string | null;
  query: string | null;
  /** app 使用应用 id，file/directory 使用绝对路径；command 仍使用 commandId。 */
  target: string | null;
  title: string | null;
  enabled: boolean;
}

export interface CommandPreference {
  enabled: boolean;
}

export interface PluginHostPreferences {
  autoDetach: boolean;
  launchAtStartup: boolean;
  sessionIdleMinutes: "inherit" | "immediate" | number;
}

export interface PluginMarketSource {
  id: string;
  name: string;
  kind: "index" | "directory" | "git";
  url: string;
  reference?: string;
  path?: string;
  enabled: boolean;
}

export interface ClipboardHistorySettings {
  maxItems: number;
  retentionDays: number;
  maxFileBytes: number;
  maxTotalFileBytes: number;
}

/** 宿主设置，对应 ~/.sol/settings.json。 */
export interface SolSettings {
  theme: ThemeMode;
  language: Language;
  hotkey: string;
  blurPolicy: BlurPolicy;
  blurDelayMs: number;
  autoPasteSeconds: AutoPasteSeconds;
  clearQueryAfterLaunch: boolean;
  spaceToOpen: boolean;
  clearSearchIdle: ClearSearchIdle;
  returnToSearch: ReturnToSearch;
  returnToSearchAfterExecute: boolean;
  pluginEscapeBehavior: "returnToSearch" | "hide";
  pluginSessionIdleMinutes: number;
  pluginPreferences: Record<string, PluginHostPreferences>;
  pluginSources: PluginMarketSource[];
  officialMarketSeeded: boolean;
  clipboardHistory: ClipboardHistorySettings;
  showHotkeyHint: boolean;
  showResultPath: boolean;
  showHostCommands: boolean;
  showRecent: boolean;
  displayMode: DisplayMode;
  logLevel: LogLevel;
  fileSearchEnabled: boolean;
  fileSearchDirectories: string[];
  quickActions: QuickAction[];
  commandPreferences: Record<string, CommandPreference>;
  maxResults: number;
  animationsEnabled: boolean;
  placeholder: string;
  windowPosition: WindowPosition;
  windowTop: number;
  autostart: boolean;
  /** 仅显式配置时让主窗口持续置顶。 */
  alwaysOnTop: boolean;
}

export interface SettingsDocument {
  schemaVersion: number;
  revision: number;
  values: SolSettings;
}

export interface SettingsDiagnostic {
  level: "warning" | "error";
  code: string;
  message: string;
}

export interface HotkeyStatus {
  accelerator: string;
  registered: boolean;
  error: string | null;
}

/** 设置快照携带 revision，用于跨窗口并发编辑检测。 */
export interface HostSettingsSnapshot {
  value: SolSettings;
  revision: number;
  diagnostics: SettingsDiagnostic[];
  hotkey: HotkeyStatus;
}

export interface SettingsSaveRequest {
  value: SolSettings;
  expectedRevision: number;
}

export interface SettingsResetRequest {
  scope: "all" | "general" | "hotkey" | "theme" | "language";
  expectedRevision: number;
}

/** 设置跨窗口传递的界面状态；由宿主内存保管，不进入用户配置。 */
export interface SettingsViewState {
  value: SolSettings;
  revision: number;
  section: "general" | "shortcuts" | "plugins" | "sync" | "about";
  search: string;
  scrolls: Record<string, number>;
  navigationScroll: number;
}

/** 剪贴板最新快照；imagePath 是受控缓存中的 PNG 绝对路径。 */
export interface ClipboardSnapshot {
  revision: number;
  capturedAt: number;
  baseline: boolean;
  text: string | null;
  html: string | null;
  rtf: string | null;
  imagePath: string | null;
  imageToken?: string | null;
  imageThumbPath: string | null;
  imageWidth: number | null;
  imageHeight: number | null;
  files: string[];
  fileTokens: string[];
  fileKinds?: Array<"file" | "folder">;
}

/** 拖入或剪贴板路径的显式授权句柄；token 只对宿主有效。 */
export interface PathGrant {
  path: string;
  kind: "file" | "directory" | "missing" | "unreadable" | "other";
  token: string | null;
}

export type CapsuleItem =
  | { kind: "text"; id: string; text: string; html?: string | null; rtf?: string | null }
  | {
      kind: "image";
      id: string;
      path: string;
      token?: string;
      thumbPath?: string | null;
      width: number;
      height: number;
      mimeType?: string;
    }
  | {
      kind: "files";
      id: string;
      paths: string[];
      tokens: string[];
      kinds?: Array<"file" | "folder">;
    };

/** 输入胶囊只在宿主内存中保存，清除即释放当前持有关系。 */
export interface InputCapsule {
  revision: number;
  items: CapsuleItem[];
}

export type InputKind = "text" | "image" | "files";

export type CommandMatchRule =
  | { type: "keyword"; value: string; mode?: "exact" | "prefix" | "fuzzy" | "regexp" }
  | {
      type: "text";
      minLength?: number;
      maxLength?: number;
      regexp?: string;
      regexpFlags?: string;
      format?: "url" | "path" | "email" | "number" | "ip";
    }
  | {
      type: "image";
      mimeTypes?: string[];
      minWidth?: number;
      maxWidth?: number;
      minHeight?: number;
      maxHeight?: number;
    }
  | { type: "file"; extensions?: string[]; minCount?: number; maxCount?: number }
  | { type: "folder"; minCount?: number; maxCount?: number }
  | { type: "paths"; itemTypes?: Array<"file" | "folder">; minCount?: number; maxCount?: number };

/** 显式 matches 只匹配声明的规则；省略时保留名称与输入类型匹配。 */
export interface CommandDescriptor {
  id: string;
  name: string;
  /** 插件指令类型；宿主命令不声明，按动作命令处理。 */
  type?: "script" | "ui";
  accepts?: InputKind[];
  matches?: CommandMatchRule[];
  iconUrl?: string | null;
  pluginId?: string;
  /** 兼容旧插件清单；已不参与任何匹配或排序逻辑。 */
  role?: "text-search" | null;
  /** 开发预览插件的指令；图标叠加 DEV 徽标。 */
  development?: boolean;
}

export interface CommandCandidate {
  command: CommandDescriptor;
  score: number;
  highlight?: SearchHighlight;
}

/** 确认执行时传递给命令的完整调用参数，query 保留原文。 */
export interface CommandInvocation {
  commandId: string;
  query: string;
  input: InputCapsule;
}

export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  configDir: string;
  logDir: string;
}

export interface HotkeyUpdateRequest {
  accelerator: string;
  expectedRevision: number;
}

export interface DiagnosticsExportResult {
  path: string;
}

export type ResultKind = "app" | "file" | "directory" | "command";
export type ResultSection = "recent" | "apps" | "files" | "commands";

/** 成功执行后写入 SQLite 的使用记录；key 是去重后的稳定目标。 */
export interface UsageRecord {
  key: string;
  kind: ResultKind;
  title: string;
  target: string;
  useCount: number;
  lastUsedAt: number;
}

export interface UsageRecordRequest {
  key: string;
  kind: ResultKind;
  title: string;
  target: string;
}

export interface PinnedEntry {
  key: string;
  kind: ResultKind;
  title: string;
  target: string;
  args: string;
}

/** 文件索引命中；path 仅能通过 files_open 打开。 */
export interface FileSearchHit {
  path: string;
  name: string;
  isDirectory: boolean;
  parent: string;
}

export interface FileIndexSnapshot {
  files: FileSearchHit[];
  roots: string[];
  count: number;
  indexing: boolean;
  revision: number;
  scannedAt: number | null;
  error: string | null;
  truncated: boolean;
}

/**
 * 前端统一结果。section 决定聚合分组，score 只用于排序，
 * target 不作为命令执行参数直接透传。
 */
export interface SearchResult {
  id: string;
  kind: ResultKind;
  title: string;
  subtitle: string | null;
  target: string;
  section: ResultSection;
  score: number;
  useCount: number;
  lastUsedAt: number | null;
  appId: string | null;
  commandId: string | null;
  /** 胜出字段的基础相关度，个性化不改变它。 */
  baseScore: number;
  iconUrl?: string | null;
  highlight?: SearchHighlight;
  development?: boolean;
}

/** Provider 接收完整输入；规范化副本不替换 query 或 input。 */
export interface SearchRequest {
  query: string;
  input: InputCapsule | null;
  requestId: number;
  signal: AbortSignal;
}

/** 本地数据源同步产出候选，不执行命令或访问系统 I/O。 */
export interface SearchProvider {
  id: ResultSection;
  search(request: SearchRequest): Iterable<SearchResult>;
}

export type MaintenanceAction = "rebuild-apps" | "rebuild-files" | "clear-cache";

export interface MaintenanceResult {
  action: MaintenanceAction;
  ok: boolean;
  message: string;
  freedBytes: number;
}

export interface PerformanceMetrics {
  /** 从进程启动到窗口可用的毫秒数。 */
  coldStartMs: number | null;
  /** 最近一次唤起的毫秒数。 */
  lastShowMs: number | null;
  appIndexMs: number | null;
  fileIndexMs: number | null;
  usageDbMs: number | null;
  residentMemoryBytes: number | null;
  appCount: number;
  fileCount: number;
  usageCount: number;
}

export { HOST_COMMAND_IDS, SYSTEM_SETTINGS } from "./host-commands";
export * from "./plugin";
export * from "./plugin-host";
export * from "./workspace";
export * from "./backup";
