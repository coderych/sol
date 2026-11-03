import type {
  AutoPasteSeconds,
  BlurPolicy,
  ClearSearchIdle,
  DisplayMode,
  Language,
  LogLevel,
  QuickAction,
  ReturnToSearch,
  SolSettings,
  ThemeMode,
  WindowPosition,
} from "../contracts";

export const SETTINGS_VERSION = 3;

export const DEFAULT_SETTINGS: SolSettings = {
  theme: "system",
  language: "zh-CN",
  hotkey: "Shift+Space",
  blurPolicy: "always",
  blurDelayMs: 200,
  autoPasteSeconds: 3,
  clearQueryAfterLaunch: true,
  clearSearchIdle: "3m",
  returnToSearch: "3m",
  showHotkeyHint: false,
  showResultPath: true,
  showHostCommands: true,
  showRecent: true,
  displayMode: "aggregate",
  logLevel: "info",
  fileSearchEnabled: true,
  fileSearchRoots: [],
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
  preferredTextSearchCommandId: null,
  maxResults: 20,
  animationsEnabled: true,
  placeholder: "",
  windowPosition: "cursor",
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
    "clearSearchIdle",
    "returnToSearch",
    "showHotkeyHint",
    "showResultPath",
    "showHostCommands",
    "showRecent",
    "displayMode",
    "logLevel",
    "fileSearchEnabled",
    "fileSearchRoots",
    "quickActions",
    "commandPreferences",
    "preferredTextSearchCommandId",
    "maxResults",
    "animationsEnabled",
    "placeholder",
    "windowPosition",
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
    showHotkeyHint: { type: "boolean", default: DEFAULT_SETTINGS.showHotkeyHint },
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
    fileSearchRoots: {
      type: "array",
      items: { type: "string", minLength: 1, maxLength: 512 },
      maxItems: 8,
      default: DEFAULT_SETTINGS.fileSearchRoots,
    },
    quickActions: {
      type: "array",
      maxItems: 12,
      default: DEFAULT_SETTINGS.quickActions,
    },
    commandPreferences: {
      type: "object",
      additionalProperties: { type: "boolean" },
      default: DEFAULT_SETTINGS.commandPreferences,
    },
    preferredTextSearchCommandId: {
      type: ["string", "null"],
      maxLength: 160,
      default: DEFAULT_SETTINGS.preferredTextSearchCommandId,
    },
    maxResults: {
      type: "integer",
      minimum: 10,
      maximum: 50,
      default: DEFAULT_SETTINGS.maxResults,
    },
    animationsEnabled: { type: "boolean", default: DEFAULT_SETTINGS.animationsEnabled },
    placeholder: { type: "string", maxLength: 80, default: DEFAULT_SETTINGS.placeholder },
    windowPosition: {
      type: "string",
      enum: WINDOW_POSITIONS,
      default: DEFAULT_SETTINGS.windowPosition,
    },
    alwaysOnTop: { type: "boolean", default: DEFAULT_SETTINGS.alwaysOnTop },
    autostart: { type: "boolean", default: DEFAULT_SETTINGS.autostart },
  },
} as const;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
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

function readCommandPreferences(value: unknown, issues: SettingsIssue[]): Record<string, boolean> {
  if (!isRecord(value)) {
    issues.push({ field: "commandPreferences", message: "必须是命令开关对象" });
    return {};
  }
  const preferences: Record<string, boolean> = {};
  for (const [key, enabled] of Object.entries(value)) {
    if (typeof enabled !== "boolean" || key.length === 0 || key.length > 160) {
      issues.push({
        field: `commandPreferences.${key}`,
        message: "命令开关必须是布尔值，命令 ID 长度不超过 160",
      });
      continue;
    }
    preferences[key] = enabled;
  }
  return preferences;
}

function readPreferredCommand(value: unknown, issues: SettingsIssue[]): string | null {
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value === "string" && value.length <= 160) {
    return value;
  }
  issues.push({
    field: "preferredTextSearchCommandId",
    message: "默认文本搜索命令必须是字符串或 null",
  });
  return null;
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
    if (!action.enabled) {
      continue;
    }
    const key = canonicalAccelerator(action.accelerator);
    if (seen.has(key)) {
      issues.push({
        field: `quickActions.${index}.accelerator`,
        message: `快捷键 ${action.accelerator} 与已有绑定冲突`,
      });
    }
    seen.add(key);
    if (action.kind === "command" && !action.commandId) {
      issues.push({ field: `quickActions.${index}.commandId`, message: "命令目标不能为空" });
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
    showHotkeyHint: readBoolean(
      value.showHotkeyHint,
      "showHotkeyHint",
      DEFAULT_SETTINGS.showHotkeyHint,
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
    fileSearchRoots: readStringList(value.fileSearchRoots, "fileSearchRoots", 8, issues),
    quickActions: readQuickActions(value.quickActions, issues),
    commandPreferences: readCommandPreferences(value.commandPreferences, issues),
    preferredTextSearchCommandId: readPreferredCommand(value.preferredTextSearchCommandId, issues),
    maxResults: readInteger(
      value.maxResults,
      "maxResults",
      10,
      50,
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
  const result = validateSettings(value);
  return { value: result.value, issues: result.issues };
}
