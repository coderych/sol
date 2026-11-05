import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppEntry,
  FileSearchHit,
  AppIndexSnapshot,
  AppInfo,
  ClipboardSnapshot,
  DiagnosticsExportResult,
  FileIndexSnapshot,
  HostErrorPayload,
  InputCapsule,
  MaintenanceAction,
  MaintenanceResult,
  PathGrant,
  PinnedEntry,
  PerformanceMetrics,
  HostSettingsSnapshot,
  SettingsSaveRequest,
  SettingsViewState,
  SolSettings,
  UsageRecord,
  UsageRecordRequest,
} from "@sol/core";

export { convertFileSrc };

export const host = {
  searchCandidates: (text: string, compact: string, targets: string[]) =>
    invoke<{ apps: AppEntry[]; files: FileSearchHit[] }>("search_candidates", {
      text,
      compact,
      targets,
    }),
  appsList: () => invoke<AppIndexSnapshot>("apps_list"),
  appsRescan: () => invoke<AppIndexSnapshot>("apps_rescan"),
  appsLaunch: (id: string) => invoke<void>("apps_launch", { id }),
  appsIcon: (id: string, size: number, dark = false) =>
    invoke<string | null>("apps_icon", { id, size, dark }),
  systemSettingsIcon: (size: number, dark = false) =>
    invoke<string | null>("system_settings_icon", { size, dark }),
  fileIcon: (token: string, size: number) => invoke<string | null>("file_icon", { token, size }),
  imagePreview: (token: string, size: number) =>
    invoke<string | null>("image_preview", { token, size }),
  pathsInspect: (paths: string[]) => invoke<PathGrant[]>("paths_inspect", { paths }),
  revokePathToken: (token: string) => invoke<void>("revoke_path_token", { token }),

  filesState: () => invoke<FileIndexSnapshot>("files_state"),
  filesRescan: () => invoke<FileIndexSnapshot>("files_rescan"),
  filesIcon: (path: string, size: number) => invoke<string | null>("files_icon", { path, size }),
  filesOpen: (path: string) => invoke<void>("files_open", { path }),
  filesReveal: (path: string) => invoke<void>("files_reveal", { path }),
  revealTarget: (path: string) => invoke<void>("reveal_target", { path }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),

  usageList: (limit = 200) => invoke<UsageRecord[]>("usage_list", { limit }),
  pinnedList: () => invoke<PinnedEntry[]>("pinned_list"),
  pinnedSet: (entry: PinnedEntry, pinned: boolean) =>
    invoke<PinnedEntry[]>("pinned_set", { entry, pinned }),
  usageRemove: (key: string) => invoke<void>("usage_remove", { key }),
  notifyError: (message: string) => invoke<void>("notify_error", { message }),
  usageRecord: (request: UsageRecordRequest) => invoke<UsageRecord>("usage_record", { request }),
  commandsRun: (commandId: string, query?: string, title?: string, pathTokens?: string[]) =>
    invoke<void>("commands_run", {
      commandId,
      query,
      title,
      ...(pathTokens ? { pathTokens } : {}),
    }),

  maintenanceRun: (action: MaintenanceAction) =>
    invoke<MaintenanceResult>("maintenance_run", { action }),
  pickDirectory: (title?: string) => invoke<string | null>("pick_directory", { title }),
  performanceMetrics: () => invoke<PerformanceMetrics>("performance_metrics"),

  settingsSectionGet: () =>
    invoke<"general" | "shortcuts" | "about" | null>("settings_section_get"),
  settingsGet: () => invoke<HostSettingsSnapshot>("settings_get"),
  settingsTransfer: (target: "main" | "settings", view: SettingsViewState) =>
    invoke<void>("settings_transfer", { target, view }),
  settingsTransferGet: () => invoke<SettingsViewState | null>("settings_transfer_get"),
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
  windowSetSize: (width: number, height: number, search = false) =>
    invoke<void>("window_set_size", { width, height, search }),
  windowSearchGeometry: () => invoke<number>("window_search_geometry"),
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
