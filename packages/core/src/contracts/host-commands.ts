import systemSettings from "./system-settings.json";

export const SYSTEM_SETTINGS = systemSettings;

/** M1 宿主可执行命令的稳定标识；与原生白名单共用夹具验证。 */
export const HOST_COMMAND_IDS: readonly string[] = [
  "sol:show",
  "sol:quick-center",
  "sol:toggle-top",
  "sol:toggle-autostart",
  "sol:config",
  "sol:logs",
  "sol:about",
  "sol:settings",
  "sol:plugins",
  "sol:settings-detached",
  "sol:rescan",
  "sol:rescan-files",
  "sol:clear-cache",
  "sol:toggle-display",
  "sol:open-url",
  "sol:copy-text",
  "sol:reveal-path",
  "sol:open-path",
  "sol:open-file",
  "sol:open-directory",
  "sol:copy-path",
  "sol:quit",
  ...SYSTEM_SETTINGS.map((entry) => entry.id),
];
