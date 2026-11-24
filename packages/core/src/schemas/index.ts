import { HOST_COMMAND_IDS } from "../contracts";
import type {
  AutoPasteSeconds,
  BlurPolicy,
  ClearSearchIdle,
  CommandPreference,
  PluginHostPreferences,
  DisplayMode,
  Language,
  LogLevel,
  QuickAction,
  ReturnToSearch,
  SolSettings,
  ThemeMode,
  WindowPosition,
} from "../contracts";

export const SETTINGS_VERSION = 1;

export const OFFICIAL_SOURCE_ID = "sol-official-market";
export const OFFICIAL_SOURCE_URL = "sol://official-market";

export const DEFAULT_PLUGIN_PREFERENCES: PluginHostPreferences = {
  autoDetach: false,
  launchAtStartup: false,
  sessionIdleMinutes: "inherit",
};

export const DEFAULT_SETTINGS: SolSettings = {
  theme: "system",
  language: "zh-CN",
  hotkey: "Shift+Space",
  blurPolicy: "always",
  blurDelayMs: 200,
  autoPasteSeconds: 3,
  clearQueryAfterLaunch: true,
  spaceToOpen: false,
  clearSearchIdle: "3m",
  returnToSearch: "3m",
  returnToSearchAfterExecute: true,
  pluginEscapeBehavior: "returnToSearch",
  pluginSessionIdleMinutes: 10,
  pluginPreferences: {},
  pluginSources: [],
  officialMarketSeeded: false,
  clipboardHistory: {
    maxItems: 1000,
    retentionDays: 30,
    maxFileBytes: 100 * 1024 * 1024,
    maxTotalFileBytes: 1024 * 1024 * 1024,
  },
  showHotkeyHint: false,
  showResultPath: true,
  showHostCommands: true,
  showRecent: true,
  displayMode: "aggregate",
  logLevel: "info",
  fileSearchEnabled: true,
  fileSearchDirectories: [],
  quickActions: [
    {
      id: "open-settings",
      accelerator: "Ctrl+Shift+S",
      kind: "settings",
      commandId: null,
      query: null,
      target: null,
      title: null,
      enabled: true,
    },
  ],
  commandPreferences: {},
  maxResults: 20,
  animationsEnabled: true,
  placeholder: "",
  windowPosition: "cursor",
  windowTop: 120,
  autostart: true,
  alwaysOnTop: false,
};

const DISPLAY_MODES: readonly DisplayMode[] = ["list", "aggregate"];
const LOG_LEVELS: readonly LogLevel[] = ["error", "warn", "info", "debug"];
const QUICK_ACTION_KINDS = [
  "show",
  "settings",
  "command",
  "toggle-display",
  "search",
  "app",
  "file",
  "directory",
] as const;

const THEMES: readonly ThemeMode[] = ["system", "light", "dark"];
const LANGUAGES: readonly Language[] = ["zh-CN", "en-US"];
const BLUR_POLICIES: readonly BlurPolicy[] = ["always", "never", "delay"];
const WINDOW_POSITIONS: readonly WindowPosition[] = ["cursor", "primary", "lastActive", "remember"];
const AUTO_PASTE_SECONDS: readonly AutoPasteSeconds[] = [0, 1, 3, 5, 10];
const RETURN_TO_SEARCH: readonly ReturnToSearch[] = [
  "immediate",
  "30s",
  "1m",
  "3m",
  "5m",
  "10m",
  "never",
];
const CLEAR_SEARCH_IDLE: readonly ClearSearchIdle[] = [
  "onShow",
  "immediate",
  "1m",
  "2m",
  "3m",
  "5m",
  "10m",
  "never",
];

export interface SettingsIssue {
  field: string;
  message: string;
}

export type SettingsValidation =
  | { ok: true; value: SolSettings; issues: [] }
  | { ok: false; value: SolSettings; issues: SettingsIssue[] };

/** 普通设置的 JSON Schema 投影，默认值只作注解，不自动填充用户值。 */
const PLUGIN_COMMAND_PATTERN =
  "^(?=[^:]{1,128}:)[a-z][a-z0-9-]*(?:\\.[a-z][a-z0-9-]*)+:[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}(?::[a-zA-Z0-9_-]{1,64})?$";
const PLUGIN_ID_PATTERN = "^(?=.{1,128}$)[a-z][a-z0-9-]*(?:\\.[a-z][a-z0-9-]*)+$";
export const SETTINGS_SCHEMA = {
  $schema: "https://json-schema.org/draft/2020-12/schema",
  $id: "sol://schemas/settings.json",
  title: "Sol 宿主设置",
  type: "object",
  additionalProperties: false,
  required: [
    "theme",
    "language",
    "hotkey",
    "blurPolicy",
    "blurDelayMs",
    "autoPasteSeconds",
    "clearQueryAfterLaunch",
    "spaceToOpen",
    "clearSearchIdle",
    "returnToSearch",
    "returnToSearchAfterExecute",
    "pluginEscapeBehavior",
    "pluginSessionIdleMinutes",
    "pluginPreferences",
    "pluginSources",
    "officialMarketSeeded",
    "clipboardHistory",
    "showHotkeyHint",
    "showResultPath",
    "showHostCommands",
    "showRecent",
    "displayMode",
    "logLevel",
    "fileSearchEnabled",
    "fileSearchDirectories",
    "quickActions",
    "commandPreferences",
    "maxResults",
    "animationsEnabled",
    "placeholder",
    "windowPosition",
    "windowTop",
    "autostart",
    "alwaysOnTop",
  ],
  properties: {
    theme: { type: "string", enum: THEMES, default: DEFAULT_SETTINGS.theme },
    language: { type: "string", enum: LANGUAGES, default: DEFAULT_SETTINGS.language },
    hotkey: { type: "string", minLength: 3, maxLength: 48, default: DEFAULT_SETTINGS.hotkey },
    blurPolicy: {
      type: "string",
      enum: BLUR_POLICIES,
      default: DEFAULT_SETTINGS.blurPolicy,
    },
    blurDelayMs: {
      type: "integer",
      minimum: 100,
      maximum: 2000,
      default: DEFAULT_SETTINGS.blurDelayMs,
    },
    autoPasteSeconds: {
      type: "integer",
      enum: AUTO_PASTE_SECONDS,
      default: DEFAULT_SETTINGS.autoPasteSeconds,
    },
    clearQueryAfterLaunch: {
      type: "boolean",
      default: DEFAULT_SETTINGS.clearQueryAfterLaunch,
    },
    spaceToOpen: { type: "boolean", default: DEFAULT_SETTINGS.spaceToOpen },
    clearSearchIdle: {
      type: "string",
      enum: CLEAR_SEARCH_IDLE,
      default: DEFAULT_SETTINGS.clearSearchIdle,
    },
    returnToSearch: {
      type: "string",
      enum: RETURN_TO_SEARCH,
      default: DEFAULT_SETTINGS.returnToSearch,
    },
    returnToSearchAfterExecute: { type: "boolean", default: true },
    pluginEscapeBehavior: {
      type: "string",
      enum: ["returnToSearch", "hide"],
      default: "returnToSearch",
    },
    pluginPreferences: {
      type: "object",
      maxProperties: 4096,
      propertyNames: { pattern: PLUGIN_ID_PATTERN },
      additionalProperties: {
        type: "object",
        additionalProperties: false,
        required: ["autoDetach", "launchAtStartup", "sessionIdleMinutes"],
        properties: {
          autoDetach: { type: "boolean" },
          launchAtStartup: { type: "boolean" },
          sessionIdleMinutes: {
            anyOf: [
              { const: "inherit" },
              { const: "immediate" },
              { type: "integer", minimum: 0, maximum: 1440 },
            ],
          },
        },
      },
      default: DEFAULT_SETTINGS.pluginPreferences,
    },
    pluginSources: {
      type: "array",
      maxItems: 16,
      items: {
        type: "object",
        additionalProperties: false,
        required: ["id", "name", "kind", "url", "enabled"],
        properties: {
          id: { type: "string", pattern: "^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$" },
          name: { type: "string", minLength: 1, maxLength: 128 },
          kind: { enum: ["index", "directory", "git"] },
          url: { type: "string", minLength: 1, maxLength: 2048 },
          reference: { type: "string", minLength: 1, maxLength: 256 },
          path: { type: "string", minLength: 1, maxLength: 512 },
          enabled: { type: "boolean" },
        },
      },
      default: DEFAULT_SETTINGS.pluginSources,
    },
    officialMarketSeeded: {
      type: "boolean",
      default: DEFAULT_SETTINGS.officialMarketSeeded,
    },
    clipboardHistory: {
      type: "object",
      additionalProperties: false,
      required: ["maxItems", "retentionDays", "maxFileBytes", "maxTotalFileBytes"],
      properties: {
        maxItems: { type: "integer", minimum: 1, maximum: 10000 },
        retentionDays: { type: "integer", minimum: 1, maximum: 3650 },
        maxFileBytes: { type: "integer", minimum: 1, maximum: 128 * 1024 * 1024 },
        maxTotalFileBytes: { type: "integer", minimum: 1, maximum: 8 * 1024 * 1024 * 1024 },
      },
      default: DEFAULT_SETTINGS.clipboardHistory,
    },
    showHotkeyHint: { type: "boolean", default: DEFAULT_SETTINGS.showHotkeyHint },
    pluginSessionIdleMinutes: {
      type: "integer",
      minimum: 0,
      maximum: 1440,
      default: DEFAULT_SETTINGS.pluginSessionIdleMinutes,
    },
    showResultPath: { type: "boolean", default: DEFAULT_SETTINGS.showResultPath },
    showHostCommands: { type: "boolean", default: DEFAULT_SETTINGS.showHostCommands },
    showRecent: { type: "boolean", default: DEFAULT_SETTINGS.showRecent },
    displayMode: {
      type: "string",
      enum: DISPLAY_MODES,
      default: DEFAULT_SETTINGS.displayMode,
    },
    logLevel: { type: "string", enum: LOG_LEVELS, default: DEFAULT_SETTINGS.logLevel },
    fileSearchEnabled: {
      type: "boolean",
      default: DEFAULT_SETTINGS.fileSearchEnabled,
    },
    fileSearchDirectories: {
      type: "array",
      items: { type: "string", minLength: 1, maxLength: 512 },
      maxItems: 8,
      default: DEFAULT_SETTINGS.fileSearchDirectories,
    },
    quickActions: {
      type: "array",
      maxItems: 12,
      default: DEFAULT_SETTINGS.quickActions,
    },
    commandPreferences: {
      type: "object",
      maxProperties: 4096,
      propertyNames: { pattern: PLUGIN_COMMAND_PATTERN },
      additionalProperties: {
        type: "object",
        required: ["enabled"],
        additionalProperties: false,
        properties: { enabled: { type: "boolean" } },
      },
      default: DEFAULT_SETTINGS.commandPreferences,
    },
    maxResults: {
      type: "integer",
      minimum: 1,
      maximum: 100,
      default: DEFAULT_SETTINGS.maxResults,
    },
    animationsEnabled: { type: "boolean", default: DEFAULT_SETTINGS.animationsEnabled },
    placeholder: { type: "string", maxLength: 80, default: DEFAULT_SETTINGS.placeholder },
    windowPosition: {
      type: "string",
      enum: WINDOW_POSITIONS,
      default: DEFAULT_SETTINGS.windowPosition,
    },
    windowTop: {
      type: "integer",
      minimum: 0,
      maximum: 2000,
      default: DEFAULT_SETTINGS.windowTop,
    },
    alwaysOnTop: { type: "boolean", default: DEFAULT_SETTINGS.alwaysOnTop },
    autostart: { type: "boolean", default: DEFAULT_SETTINGS.autostart },
  },
} as const;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readClipboardHistory(
  value: unknown,
  issues: SettingsIssue[],
): SolSettings["clipboardHistory"] {
  if (
    isRecord(value) &&
    Object.keys(value).length === 4 &&
    Number.isInteger(value.maxItems) &&
    Number(value.maxItems) >= 1 &&
    Number(value.maxItems) <= 10000 &&
    Number.isInteger(value.retentionDays) &&
    Number(value.retentionDays) >= 1 &&
    Number(value.retentionDays) <= 3650 &&
    Number.isInteger(value.maxFileBytes) &&
    Number(value.maxFileBytes) >= 1 &&
    Number(value.maxFileBytes) <= 128 * 1024 * 1024 &&
    Number.isInteger(value.maxTotalFileBytes) &&
    Number(value.maxTotalFileBytes) >= Number(value.maxFileBytes) &&
    Number(value.maxTotalFileBytes) <= 8 * 1024 * 1024 * 1024
  ) {
    return value as unknown as SolSettings["clipboardHistory"];
  }
  issues.push({ field: "clipboardHistory", message: "历史数量、期限和文件容量限制无效" });
  return { ...DEFAULT_SETTINGS.clipboardHistory };
}

function readPluginSources(value: unknown, issues: SettingsIssue[]): SolSettings["pluginSources"] {
  const ids = new Set<string>();
  const locations = new Set<string>();
  const locationKey = (url: unknown, reference: unknown, path: unknown): string =>
    [url, reference, path].map((part) => (typeof part === "string" ? part : "")).join("\n");
  const validLocation = (location: unknown): location is string => {
    if (
      typeof location !== "string" ||
      location.length > 2048 ||
      Array.from(location).some((character) => character.charCodeAt(0) < 32)
    )
      return false;
    if (location === OFFICIAL_SOURCE_URL) return true;
    if (/^(?:[a-zA-Z]:[\\/]|\\\\|\/)/.test(location)) return true;
    try {
      const url = new URL(location);
      return ["http:", "https:", "file:"].includes(url.protocol) && !url.username && !url.password;
    } catch {
      return false;
    }
  };
  const validPath = (path: unknown): path is string =>
    typeof path === "string" &&
    path.length > 0 &&
    path.length <= 512 &&
    !path.includes("\\") &&
    !path.includes(":") &&
    !path.includes("\u0000") &&
    path.split("/").every((part) => part !== "" && part !== "." && part !== "..");
  if (
    !Array.isArray(value) ||
    value.length > 16 ||
    value.some((source) => {
      if (
        !isRecord(source) ||
        Object.keys(source).some(
          (key) => !["id", "name", "kind", "url", "reference", "path", "enabled"].includes(key),
        ) ||
        typeof source.id !== "string" ||
        !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(source.id) ||
        ids.has(source.id) ||
        typeof source.name !== "string" ||
        !source.name.trim() ||
        source.name.length > 128 ||
        !["index", "directory", "git"].includes(source.kind as string) ||
        !validLocation(source.url) ||
        locations.has(locationKey(source.url, source.reference, source.path)) ||
        typeof source.enabled !== "boolean" ||
        (source.reference !== undefined &&
          (source.kind !== "git" ||
            typeof source.reference !== "string" ||
            !/^[a-zA-Z0-9][a-zA-Z0-9._/-]{0,255}$/.test(source.reference) ||
            source.reference.includes(".."))) ||
        (source.path !== undefined && (source.kind !== "git" || !validPath(source.path)))
      )
        return true;
      ids.add(source.id);
      locations.add(locationKey(source.url, source.reference, source.path));
      return false;
    })
  ) {
    issues.push({
      field: "pluginSources",
      message:
        "市场源最多 16 个，ID 唯一，URL、分支与路径组合唯一；填写名称、类型和无内嵌凭据的 URL 或绝对路径，reference 与 path 仅用于 Git 来源",
    });
    return [];
  }
  return value as SolSettings["pluginSources"];
}

function readPluginPreferences(
  value: unknown,
  issues: SettingsIssue[],
): SolSettings["pluginPreferences"] {
  if (
    !isRecord(value) ||
    Object.keys(value).length > 4096 ||
    Object.entries(value).some(
      ([id, pref]) =>
        !new RegExp(PLUGIN_ID_PATTERN).test(id) ||
        !isRecord(pref) ||
        Object.keys(pref).length !== 3 ||
        typeof pref.autoDetach !== "boolean" ||
        typeof pref.launchAtStartup !== "boolean" ||
        !(
          pref.sessionIdleMinutes === "inherit" ||
          pref.sessionIdleMinutes === "immediate" ||
          (typeof pref.sessionIdleMinutes === "number" &&
            Number.isInteger(pref.sessionIdleMinutes) &&
            pref.sessionIdleMinutes >= 0 &&
            pref.sessionIdleMinutes <= 1440)
        ),
    )
  ) {
    issues.push({
      field: "pluginPreferences",
      message:
        "插件偏好须使用有效插件 ID、两个布尔开关及 inherit、immediate 或 0–1440 整数分钟，最多 4096 项",
    });
    return {};
  }
  return value as SolSettings["pluginPreferences"];
}

function readEnum<T extends string>(
  value: unknown,
  allowed: readonly T[],
  field: string,
  fallback: T,
  issues: SettingsIssue[],
): T {
  if (typeof value === "string" && (allowed as readonly string[]).includes(value)) {
    return value as T;
  }
  issues.push({ field, message: `必须是 ${allowed.join(" / ")} 之一` });
  return fallback;
}

function readChoice<T>(
  value: unknown,
  allowed: readonly T[],
  field: string,
  fallback: T,
  issues: SettingsIssue[],
): T {
  if ((allowed as readonly unknown[]).includes(value)) {
    return value as T;
  }
  issues.push({ field, message: `必须是 ${allowed.join(" / ")} 之一` });
  return fallback;
}

function readBoolean(
  value: unknown,
  field: string,
  fallback: boolean,
  issues: SettingsIssue[],
): boolean {
  if (typeof value === "boolean") {
    return value;
  }
  issues.push({ field, message: "必须是布尔值" });
  return fallback;
}

function readInteger(
  value: unknown,
  field: string,
  min: number,
  max: number,
  fallback: number,
  issues: SettingsIssue[],
): number {
  if (typeof value === "number" && Number.isInteger(value) && value >= min && value <= max) {
    return value;
  }
  issues.push({ field, message: `必须是 ${min} 到 ${max} 之间的整数` });
  return fallback;
}

function readText(
  value: unknown,
  field: string,
  maxLength: number,
  fallback: string,
  issues: SettingsIssue[],
): string {
  if (typeof value === "string" && value.length <= maxLength) {
    return value;
  }
  issues.push({ field, message: `必须是长度不超过 ${maxLength} 的字符串` });
  return fallback;
}

/** 快捷键至少包含一个修饰键与一个非空按键。 */
export function isValidHotkey(value: string): boolean {
  const parts = value
    .split("+")
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (parts.length < 2) {
    return false;
  }
  const modifiers = new Set(["alt", "ctrl", "control", "shift", "super", "meta", "cmd"]);
  const modifiersUsed = parts.slice(0, -1).filter((part) => modifiers.has(part.toLowerCase()));
  return modifiersUsed.length === parts.length - 1;
}

/** 插件指令标识可以在插件尚未安装时保存，执行时仍由宿主复核。 */
export function isPluginCommandId(value: string): boolean {
  const [plugin, code, variant, extra] = value.split(":");
  return Boolean(
    plugin &&
    plugin.length <= 128 &&
    /^[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)+$/.test(plugin) &&
    code &&
    /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(code) &&
    (variant === undefined || /^[a-zA-Z0-9_-]{1,64}$/.test(variant)) &&
    extra === undefined,
  );
}

function readCommandPreferences(
  value: unknown,
  issues: SettingsIssue[],
): Record<string, CommandPreference> {
  if (
    !isRecord(value) ||
    Object.keys(value).length > 4096 ||
    Object.entries(value).some(
      ([id, pref]) =>
        !isPluginCommandId(id) ||
        !isRecord(pref) ||
        Object.keys(pref).length !== 1 ||
        typeof pref.enabled !== "boolean",
    )
  ) {
    issues.push({
      field: "commandPreferences",
      message: "指令偏好须使用有效插件指令 ID 和 enabled 布尔值，最多 4096 项",
    });
    return {};
  }
  return Object.fromEntries(
    Object.entries(value).map(([id, pref]) => [
      id,
      { enabled: (pref as Record<string, boolean>).enabled! },
    ]),
  );
}

function readStringList(
  value: unknown,
  field: string,
  maxItems: number,
  issues: SettingsIssue[],
): string[] {
  if (!Array.isArray(value)) {
    issues.push({ field, message: "必须是字符串数组" });
    return [];
  }
  const items = value.filter((item): item is string => typeof item === "string");
  if (items.length !== value.length || items.length > maxItems) {
    issues.push({ field, message: `最多 ${maxItems} 个字符串路径` });
    return items.slice(0, maxItems);
  }
  return [...new Set(items.map((item) => item.trim()).filter((item) => item.length > 0))];
}

function readQuickActions(value: unknown, issues: SettingsIssue[]): QuickAction[] {
  if (!Array.isArray(value)) {
    issues.push({ field: "quickActions", message: "必须是数组" });
    return [];
  }
  if (value.length > 12) {
    issues.push({ field: "quickActions", message: "最多 12 个快捷动作" });
  }
  const actions: QuickAction[] = [];
  const ids = new Set<string>();
  for (const [index, item] of value.slice(0, 12).entries()) {
    if (typeof item !== "object" || item === null || Array.isArray(item)) {
      issues.push({ field: `quickActions.${index}`, message: "必须是对象" });
      continue;
    }
    const candidate = item as Record<string, unknown>;
    const kind = candidate.kind;
    if (typeof kind !== "string" || !(QUICK_ACTION_KINDS as readonly string[]).includes(kind)) {
      issues.push({ field: `quickActions.${index}.kind`, message: "未知的动作类型" });
      continue;
    }
    const accelerator =
      typeof candidate.accelerator === "string" ? candidate.accelerator.trim() : "";
    if (!isValidHotkey(accelerator)) {
      issues.push({
        field: `quickActions.${index}.accelerator`,
        message: "快捷键必须包含修饰键",
      });
      continue;
    }
    const id =
      typeof candidate.id === "string" && candidate.id.length > 0 ? candidate.id : `qa-${index}`;
    if (ids.has(id)) {
      issues.push({ field: `quickActions.${index}.id`, message: "动作 id 必须唯一" });
      continue;
    }
    ids.add(id);
    actions.push({
      id,
      accelerator,
      kind: kind as QuickAction["kind"],
      commandId: typeof candidate.commandId === "string" ? candidate.commandId : null,
      query: typeof candidate.query === "string" ? candidate.query.slice(0, 200) : null,
      target: typeof candidate.target === "string" ? candidate.target : null,
      title: typeof candidate.title === "string" ? candidate.title.slice(0, 200) : null,
      enabled: candidate.enabled !== false,
    });
  }
  return actions;
}

/** 统一修饰键别名，避免 Ctrl/Control 等写法绕过冲突检查。 */
export function canonicalAccelerator(value: string): string {
  return value
    .split("+")
    .map((part) => {
      const key = part.trim().toLocaleLowerCase();
      if (key === "control") {
        return "ctrl";
      }
      if (key === "meta" || key === "cmd" || key === "command") {
        return "super";
      }
      return key;
    })
    .join("+");
}

/** 快捷中心冲突：主唤起键与任意两条启用项都不可重复。 */
export function quickActionConflicts(
  hotkey: string,
  actions: readonly QuickAction[],
): SettingsIssue[] {
  const issues: SettingsIssue[] = [];
  const seen = new Set([canonicalAccelerator(hotkey)]);
  for (const [index, action] of actions.entries()) {
    const key = canonicalAccelerator(action.accelerator);
    if (action.enabled && seen.has(key)) {
      issues.push({
        field: `quickActions.${index}.accelerator`,
        message: `快捷键 ${action.accelerator} 与已有绑定冲突`,
      });
    }
    if (action.enabled) seen.add(key);
    if (
      action.kind === "command" &&
      (!action.commandId ||
        (!HOST_COMMAND_IDS.includes(action.commandId) && !isPluginCommandId(action.commandId)))
    ) {
      issues.push({ field: `quickActions.${index}.commandId`, message: "命令目标无效" });
    }
    if (
      (action.kind === "app" || action.kind === "file" || action.kind === "directory") &&
      !action.target
    ) {
      issues.push({ field: `quickActions.${index}.target`, message: "目标不能为空" });
    }
    if (action.kind === "search" && !action.query?.trim()) {
      issues.push({ field: `quickActions.${index}.query`, message: "搜索内容不能为空" });
    }
  }
  return issues;
}

/**
 * 校验完整设置对象。非法字段逐项返回，不改写调用方输入；
 * 返回值中的 value 仅用于诊断展示，保存失败时不应落盘。
 */
export function validateSettings(value: unknown): SettingsValidation {
  if (!isRecord(value)) {
    return {
      ok: false,
      value: { ...DEFAULT_SETTINGS },
      issues: [{ field: "$", message: "设置必须是对象" }],
    };
  }

  const issues: SettingsIssue[] = [];
  const settings: SolSettings = {
    theme: readEnum(value.theme, THEMES, "theme", DEFAULT_SETTINGS.theme, issues),
    language: readEnum(value.language, LANGUAGES, "language", DEFAULT_SETTINGS.language, issues),
    hotkey: readText(value.hotkey, "hotkey", 48, DEFAULT_SETTINGS.hotkey, issues),
    blurPolicy: readEnum(
      value.blurPolicy,
      BLUR_POLICIES,
      "blurPolicy",
      DEFAULT_SETTINGS.blurPolicy,
      issues,
    ),
    blurDelayMs: readInteger(
      value.blurDelayMs,
      "blurDelayMs",
      100,
      2000,
      DEFAULT_SETTINGS.blurDelayMs,
      issues,
    ),
    clearQueryAfterLaunch: readBoolean(
      value.clearQueryAfterLaunch,
      "clearQueryAfterLaunch",
      DEFAULT_SETTINGS.clearQueryAfterLaunch,
      issues,
    ),
    spaceToOpen: readBoolean(
      value.spaceToOpen,
      "spaceToOpen",
      DEFAULT_SETTINGS.spaceToOpen,
      issues,
    ),
    autoPasteSeconds: readChoice(
      value.autoPasteSeconds,
      AUTO_PASTE_SECONDS,
      "autoPasteSeconds",
      DEFAULT_SETTINGS.autoPasteSeconds,
      issues,
    ),
    clearSearchIdle: readChoice(
      value.clearSearchIdle,
      CLEAR_SEARCH_IDLE,
      "clearSearchIdle",
      DEFAULT_SETTINGS.clearSearchIdle,
      issues,
    ),
    returnToSearch: readChoice(
      value.returnToSearch,
      RETURN_TO_SEARCH,
      "returnToSearch",
      DEFAULT_SETTINGS.returnToSearch,
      issues,
    ),
    returnToSearchAfterExecute: readBoolean(
      value.returnToSearchAfterExecute,
      "returnToSearchAfterExecute",
      true,
      issues,
    ),
    pluginEscapeBehavior: readChoice(
      value.pluginEscapeBehavior,
      ["returnToSearch", "hide"] as const,
      "pluginEscapeBehavior",
      "returnToSearch",
      issues,
    ),
    pluginPreferences: readPluginPreferences(value.pluginPreferences, issues),
    pluginSources: readPluginSources(value.pluginSources, issues),
    officialMarketSeeded: readBoolean(
      value.officialMarketSeeded,
      "officialMarketSeeded",
      DEFAULT_SETTINGS.officialMarketSeeded,
      issues,
    ),
    clipboardHistory: readClipboardHistory(value.clipboardHistory, issues),
    showHotkeyHint: readBoolean(
      value.showHotkeyHint,
      "showHotkeyHint",
      DEFAULT_SETTINGS.showHotkeyHint,
      issues,
    ),
    pluginSessionIdleMinutes: readInteger(
      value.pluginSessionIdleMinutes,
      "pluginSessionIdleMinutes",
      0,
      1440,
      DEFAULT_SETTINGS.pluginSessionIdleMinutes,
      issues,
    ),
    showResultPath: readBoolean(
      value.showResultPath,
      "showResultPath",
      DEFAULT_SETTINGS.showResultPath,
      issues,
    ),
    showHostCommands: readBoolean(
      value.showHostCommands,
      "showHostCommands",
      DEFAULT_SETTINGS.showHostCommands,
      issues,
    ),
    showRecent: readBoolean(value.showRecent, "showRecent", DEFAULT_SETTINGS.showRecent, issues),
    displayMode: readEnum(
      value.displayMode,
      DISPLAY_MODES,
      "displayMode",
      DEFAULT_SETTINGS.displayMode,
      issues,
    ),
    logLevel: readEnum(value.logLevel, LOG_LEVELS, "logLevel", DEFAULT_SETTINGS.logLevel, issues),
    fileSearchEnabled: readBoolean(
      value.fileSearchEnabled,
      "fileSearchEnabled",
      DEFAULT_SETTINGS.fileSearchEnabled,
      issues,
    ),
    fileSearchDirectories: readStringList(
      value.fileSearchDirectories,
      "fileSearchDirectories",
      8,
      issues,
    ),
    quickActions: readQuickActions(value.quickActions, issues),
    commandPreferences: readCommandPreferences(value.commandPreferences, issues),
    maxResults: readInteger(
      value.maxResults,
      "maxResults",
      1,
      100,
      DEFAULT_SETTINGS.maxResults,
      issues,
    ),
    animationsEnabled: readBoolean(
      value.animationsEnabled,
      "animationsEnabled",
      DEFAULT_SETTINGS.animationsEnabled,
      issues,
    ),
    placeholder: readText(
      value.placeholder,
      "placeholder",
      80,
      DEFAULT_SETTINGS.placeholder,
      issues,
    ),
    windowPosition: readEnum(
      value.windowPosition,
      WINDOW_POSITIONS,
      "windowPosition",
      DEFAULT_SETTINGS.windowPosition,
      issues,
    ),
    windowTop: readInteger(
      value.windowTop,
      "windowTop",
      0,
      2000,
      DEFAULT_SETTINGS.windowTop,
      issues,
    ),
    autostart: readBoolean(value.autostart, "autostart", DEFAULT_SETTINGS.autostart, issues),
    alwaysOnTop: readBoolean(
      value.alwaysOnTop,
      "alwaysOnTop",
      DEFAULT_SETTINGS.alwaysOnTop,
      issues,
    ),
  };

  if (!isValidHotkey(settings.hotkey)) {
    issues.push({ field: "hotkey", message: "快捷键必须包含修饰键，例如 Alt+Space" });
  }
  issues.push(...quickActionConflicts(settings.hotkey, settings.quickActions));

  return issues.length === 0
    ? { ok: true, value: settings, issues: [] }
    : { ok: false, value: settings, issues };
}

/** 文件加载时合并默认值；非法字段回退默认并保留逐项诊断。 */
export function normalizeSettings(value: unknown): {
  value: SolSettings;
  issues: SettingsIssue[];
} {
  if (!isRecord(value)) {
    const result = validateSettings(value);
    return { value: result.value, issues: result.issues };
  }
  const merged: Record<string, unknown> = { ...DEFAULT_SETTINGS, ...value };
  if (!("fileSearchDirectories" in value) && "fileSearchRoots" in value) {
    merged.fileSearchDirectories = value.fileSearchRoots;
  }
  if (!("clearSearchIdle" in value) && typeof value.clearQueryOnShow === "boolean") {
    merged.clearSearchIdle = value.clearQueryOnShow ? "onShow" : "never";
  }
  const result = validateSettings(merged);
  return { value: result.value, issues: result.issues };
}
