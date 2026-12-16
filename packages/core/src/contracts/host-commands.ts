import systemSettings from "./system-settings.json";

export type SystemSettingPlatform = "windows" | "macos" | "linux";

export interface SystemSettingEntry {
  id: string;
  name: Record<"zh-CN" | "en-US", string>;
  keywords: string[];
  uri: string;
  platforms: SystemSettingPlatform[];
  uris?: Partial<Record<SystemSettingPlatform, string>>;
  platformName?: Partial<Record<SystemSettingPlatform, Record<"zh-CN" | "en-US", string>>>;
}

export const SYSTEM_SETTINGS: readonly SystemSettingEntry[] =
  systemSettings as readonly SystemSettingEntry[];

export function systemSettingsForPlatform(platform: SystemSettingPlatform): SystemSettingEntry[] {
  return SYSTEM_SETTINGS.filter((entry) => entry.platforms.includes(platform));
}

/** M1 宿主可执行命令的稳定标识；与原生白名单共用夹具验证。 */
export const HOST_COMMAND_IDS: readonly string[] = [
  "sol:quick-center",
  "sol:config",
  "sol:logs",
  "sol:about",
  "sol:settings",
  "sol:plugins",
  "sol:rescan",
  "sol:rescan-files",
  "sol:clear-cache",
  "sol:toggle-display",
  "sol:open-url",
  "sol:reveal-path",
  "sol:open-path",
  "sol:open-file",
  "sol:open-directory",
  "sol:copy-path",
  "sol:quit",
  ...SYSTEM_SETTINGS.map((entry) => entry.id),
];
