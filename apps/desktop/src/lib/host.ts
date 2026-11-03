import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppIndexSnapshot,
  AppInfo,
  ClipboardSnapshot,
  DiagnosticsExportResult,
  FileIndexSnapshot,
  FileSearchHit,
  HostErrorPayload,
  InputCapsule,
  InstalledPluginInfo,
  MaintenanceAction,
  MaintenanceResult,
  PathGrant,
  PerformanceMetrics,
  PluginMatchHit,
  PluginMatchRequest,
  PluginRunRequest,
  PluginRunResult,
  PluginSessionInfo,
  PluginSettingsDetails,
  HostSettingsSnapshot,
  SettingsSaveRequest,
  SolSettings,
  UsageRecord,
  UsageRecordRequest,
} from "@sol/core";

export { convertFileSrc };

export const host = {
  appsList: () => invoke<AppIndexSnapshot>("apps_list"),
  appsRescan: () => invoke<AppIndexSnapshot>("apps_rescan"),
  appsLaunch: (id: string) => invoke<void>("apps_launch", { id }),
  appsIcon: (id: string, size: number, dark = false) =>
    invoke<string | null>("apps_icon", { id, size, dark }),
  fileIcon: (token: string, size: number) => invoke<string | null>("file_icon", { token, size }),
  imagePreview: (token: string, size: number) =>
    invoke<string | null>("image_preview", { token, size }),
  pathsInspect: (paths: string[]) => invoke<PathGrant[]>("paths_inspect", { paths }),
  revokePathToken: (token: string) => invoke<void>("revoke_path_token", { token }),

  filesState: () => invoke<FileIndexSnapshot>("files_state"),
  filesSearch: (query: string, limit: number) =>
    invoke<FileSearchHit[]>("files_search", { query, limit }),
  filesRescan: () => invoke<FileIndexSnapshot>("files_rescan"),
  filesIcon: (path: string, size: number) => invoke<string | null>("files_icon", { path, size }),
  filesOpen: (path: string) => invoke<void>("files_open", { path }),
  filesReveal: (path: string) => invoke<void>("files_reveal", { path }),
  revealTarget: (path: string) => invoke<void>("reveal_target", { path }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),

  usageList: (limit = 200) => invoke<UsageRecord[]>("usage_list", { limit }),
  usageRemove: (key: string) => invoke<void>("usage_remove", { key }),
  notifyError: (message: string) => invoke<void>("notify_error", { message }),
  usageRecord: (request: UsageRecordRequest) => invoke<UsageRecord>("usage_record", { request }),
  commandsRun: (commandId: string, query?: string, title?: string) =>
    invoke<void>("commands_run", { commandId, query, title }),

  maintenanceRun: (action: MaintenanceAction) =>
    invoke<MaintenanceResult>("maintenance_run", { action }),
  pickDirectory: (title?: string) => invoke<string | null>("pick_directory", { title }),
  performanceMetrics: () => invoke<PerformanceMetrics>("performance_metrics"),

  settingsGet: () => invoke<HostSettingsSnapshot>("settings_get"),
  settingsSave: (request: SettingsSaveRequest) =>
    invoke<HostSettingsSnapshot>("settings_save", { request }),
  settingsReset: (scope: string, expectedRevision: number) =>
    invoke<HostSettingsSnapshot>("settings_reset", { request: { scope, expectedRevision } }),
  hotkeySetRecording: (active: boolean) => invoke<boolean>("hotkey_set_recording", { active }),

  clipboardLatest: () => invoke<ClipboardSnapshot>("clipboard_latest"),
  clipboardRead: () => invoke<ClipboardSnapshot>("clipboard_read"),
  clipboardWriteText: (text: string) => invoke<void>("clipboard_write_text", { text }),
  releaseCachedAsset: (path: string) => invoke<void>("release_cached_asset", { path }),

  windowShow: () => invoke<void>("window_show"),
  windowHide: () => invoke<void>("window_hide"),
  windowToggle: () => invoke<void>("window_toggle"),
  windowSetSize: (width: number, height: number) =>
    invoke<void>("window_set_size", { width, height }),
  windowSetBlurSuppressed: (active: boolean) =>
    invoke<void>("window_set_blur_suppressed", { active }),
  windowOpenSettings: () => invoke<void>("window_open_settings"),
  windowShowSettings: () => invoke<void>("window_show_settings"),
  windowControl: (
    target: "main" | "settings",
    action: "minimize" | "maximize" | "close" | "attach",
  ) => invoke<void>("window_control", { target, action }),

  appInfo: () => invoke<AppInfo>("app_info"),
  appQuit: () => invoke<void>("app_quit"),
  diagnosticsExport: () => invoke<DiagnosticsExportResult>("diagnostics_export"),

  pluginsList: () => invoke<InstalledPluginInfo[]>("plugins_list"),
  pluginsInstall: (path: string) =>
    invoke<InstalledPluginInfo>("plugins_install", { request: { path } }),
  pluginsSetEnabled: (pluginId: string, enabled: boolean) =>
    invoke<void>("plugins_set_enabled", { request: { pluginId, enabled } }),
  pluginsUninstall: (pluginId: string, removeData: boolean) =>
    invoke<void>("plugins_uninstall", { request: { pluginId, removeData } }),
  pluginsMatch: (request: PluginMatchRequest) =>
    invoke<PluginMatchHit[]>("plugins_match", { request }),
  pluginsRun: (request: PluginRunRequest) => invoke<PluginRunResult>("plugins_run", { request }),
  pluginsSettingsGet: (pluginId: string) =>
    invoke<PluginSettingsDetails>("plugins_settings_get", { pluginId }),
  pluginsSettingsSave: (
    pluginId: string,
    values: Record<string, unknown>,
    expectedRevision: number,
  ) =>
    invoke<PluginSettingsDetails>("plugins_settings_save", {
      request: { pluginId, values, expectedRevision },
    }),
  pluginsSettingsReset: (pluginId: string, expectedRevision: number) =>
    invoke<PluginSettingsDetails>("plugins_settings_reset", {
      request: { pluginId, expectedRevision },
    }),
  pluginsSecret: (pluginId: string, field: string) =>
    invoke<boolean>("plugins_secret", { request: { pluginId, field } }),
  pluginsSetSecret: (pluginId: string, field: string, value: string) =>
    invoke<void>("plugins_set_secret", { request: { pluginId, field, value } }),
  pluginsRemoveSecret: (pluginId: string, field: string) =>
    invoke<void>("plugins_remove_secret", { request: { pluginId, field } }),
  pluginsSetPanelBounds: (
    sessionId: string,
    x: number,
    y: number,
    width: number,
    height: number,
    radius: number,
  ) =>
    invoke<void>("plugins_set_panel_bounds", {
      request: { sessionId, x, y, width, height, radius },
    }),
  pluginsSubInput: (sessionId: string, value: string, event: "change" | "submit") =>
    invoke<void>("plugins_sub_input", { request: { sessionId, value, event } }),
  pluginsShowMenu: (sessionId: string, x: number, y: number) =>
    invoke<void>("plugins_show_menu", { sessionId, x, y }),
  pluginsCloseView: (sessionId: string) => invoke<void>("plugins_close_view", { sessionId }),
  pluginsDetachView: (sessionId: string) => invoke<void>("plugins_detach_view", { sessionId }),
  pluginsAttachView: (sessionId: string) => invoke<void>("plugins_attach_view", { sessionId }),
  pluginsReloadView: (sessionId: string) => invoke<void>("plugins_reload_view", { sessionId }),
  pluginsSessionInfo: (sessionId: string) =>
    invoke<PluginSessionInfo>("plugins_session_info", { sessionId }),
  pluginsSetCommandEnabled: (commandId: string, enabled: boolean) =>
    invoke<void>("plugins_set_command_enabled", { commandId, enabled }),
  pluginsSetPreferredTextSearch: (commandId: string | null) =>
    invoke<void>("plugins_set_preferred_text_search", { commandId }),
  pluginsOpenSettings: (pluginId: string) => invoke<void>("plugins_open_settings", { pluginId }),
  pluginShellControl: (action: "minimize" | "maximize" | "hide") =>
    invoke<void>("plugin_shell_control", { action }),
};

export function listenHost<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return getCurrentWindow().listen<T>(event, (message) => handler(message.payload));
}

/** invoke 拒绝值是序列化后的 HostError；其它异常保留原始文本。 */
export function asHostError(error: unknown): HostErrorPayload {
  if (typeof error === "object" && error !== null) {
    const candidate = error as Partial<HostErrorPayload>;
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return {
        code: candidate.code,
        message: candidate.message,
        detail: typeof candidate.detail === "string" ? candidate.detail : null,
      };
    }
  }
  return { code: "unknown", message: String(error), detail: null };
}

export function assetUrl(path: string | null | undefined): string | null {
  if (!path) {
    return null;
  }
  return convertFileSrc(path);
}

export type { InputCapsule, SolSettings };
