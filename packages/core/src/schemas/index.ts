import { HOST_COMMAND_IDS } from "../contracts";
import defaults from "./default-settings.json";
import type { PluginHostPreferences, QuickAction, SolSettings } from "../contracts";

export const OFFICIAL_SOURCE_ID = "sol-official-market";
export const OFFICIAL_SOURCE_URL = "sol://official-market";

export const DEFAULT_PLUGIN_PREFERENCES: PluginHostPreferences = {
  autoDetach: false,
  launchAtStartup: false,
  sessionIdleMinutes: "inherit",
};

export const DEFAULT_SETTINGS = defaults as SolSettings;
export const SETTINGS_VERSION = 1;

export interface SettingsIssue {
  field: string;
  message: string;
}

const MODIFIER_ALIASES: Record<string, string> = {
  alt: "alt",
  ctrl: "ctrl",
  control: "ctrl",
  shift: "shift",
  super: "super",
  meta: "super",
  cmd: "super",
  command: "super",
  commandorcontrol: "commandorcontrol",
};

function canonicalModifier(part: string): string | null {
  return MODIFIER_ALIASES[part.trim().toLowerCase()] ?? null;
}

/** 快捷键至少包含一个修饰键与一个非修饰键，且修饰键不可重复。 */
export function isValidHotkey(value: string): boolean {
  const rawParts = value.split("+").map((part) => part.trim());
  if (rawParts.length < 2 || rawParts.some((part) => part.length === 0)) {
    return false;
  }
  const key = rawParts[rawParts.length - 1]!;
  if (canonicalModifier(key) !== null) {
    return false;
  }
  const seen = new Set<string>();
  for (const part of rawParts.slice(0, -1)) {
    const normalized = canonicalModifier(part);
    if (normalized === null || seen.has(normalized)) {
      return false;
    }
    seen.add(normalized);
  }
  return true;
}

const PLUGIN_COMMAND_RE =
  /^(?=[^:]{1,128}:)[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)+:[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}(?::[a-zA-Z0-9_-]{1,64})?$/;

/** 插件指令标识可以在插件尚未安装时保存，执行时仍由宿主复核。 */
export function isPluginCommandId(value: string): boolean {
  return PLUGIN_COMMAND_RE.test(value);
}

/** 统一修饰键别名并按字典序排列修饰键，避免顺序或别名差异绕过冲突检查。 */
export function canonicalAccelerator(value: string): string {
  const parts = value
    .split("+")
    .map((part) => part.trim().toLocaleLowerCase())
    .filter((part) => part.length > 0);
  if (parts.length === 0) return "";
  if (parts.length === 1) return canonicalModifier(parts[0]!) ?? parts[0]!;
  const modifiers = parts
    .slice(0, -1)
    .map((part) => canonicalModifier(part) ?? part)
    .sort();
  const key = parts[parts.length - 1]!;
  return [...modifiers, canonicalModifier(key) ?? key].join("+");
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
