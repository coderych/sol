export * from "./plugin";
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
};
