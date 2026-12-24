import { test as base, expect, type Page } from "@playwright/test";
import {
  DEFAULT_SETTINGS,
  type AppEntry,
  type ClipboardSnapshot,
  type FileSearchHit,
  type HostErrorPayload,
  type HostSettingsSnapshot,
  type PinnedEntry,
  type SettingsViewState,
  type SolSettings,
  type UsageRecord,
} from "@sol/core";

export interface IpcCall {
  command: string;
  args: Record<string, unknown>;
}

export interface BrowserHostState {
  settings: HostSettingsSnapshot;
  apps: AppEntry[];
  files: FileSearchHit[];
  usage: UsageRecord[];
  pins: PinnedEntry[];
  clipboard: ClipboardSnapshot;
  calls: IpcCall[];
  failNext: Record<string, HostErrorPayload>;
  delays: Record<string, number>;
  pickedDirectory: string | null;
  transfer: SettingsViewState | null;
  visible: boolean;
}

declare global {
  interface Window {
    __SOL_E2E__: {
      state: BrowserHostState;
      emit: (event: string, payload?: unknown) => void;
    };
    __TAURI_INTERNALS__: {
      invoke: <T>(command: string, args?: Record<string, unknown>) => Promise<T>;
      metadata: {
        currentWindow: { label: string };
        currentWebview: { label: string; windowLabel: string };
      };
      transformCallback: (callback: (payload: unknown) => void) => number;
      unregisterCallback: (id: number) => void;
      convertFileSrc: (path: string) => string;
    };
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: (event: string, id: number) => void };
  }
}

export const apps: AppEntry[] = [
  "Google Chrome",
  "Visual Studio Code",
  "微信",
  "Chrome Canary",
].map((name, index) => ({
  id: `app-${index}`,
  name,
  target: `C:\\Sol E2E\\${name}.exe`,
  args: "",
  workingDir: null,
  iconTarget: null,
  source: "start-menu",
}));
export const files: FileSearchHit[] = [
  {
    name: "项目计划.txt",
    path: "C:\\Sol E2E\\项目计划.txt",
    parent: "C:\\Sol E2E",
    isDirectory: false,
  },
  { name: "项目资料", path: "C:\\Sol E2E\\项目资料", parent: "C:\\Sol E2E", isDirectory: true },
];

async function installHost(page: Page, settings: SolSettings): Promise<void> {
  await page.addInitScript(
    ({ defaults, apps, files, settings }) => {
      const stored = localStorage.getItem("sol-e2e-settings");
      const value = stored
        ? (JSON.parse(stored) as HostSettingsSnapshot)
        : {
            value: settings,
            revision: 1,
            diagnostics: [],
            hotkey: { accelerator: settings.hotkey, registered: true, error: null },
          };
      const state: BrowserHostState = {
        settings: value,
        apps,
        files,
        usage: [],
        pins: [],
        clipboard: {
          revision: 1,
          capturedAt: Date.now(),
          baseline: true,
          text: null,
          html: null,
          rtf: null,
          imagePath: null,
          imageThumbPath: null,
          imageWidth: null,
          imageHeight: null,
          files: [],
          fileTokens: [],
        },
        calls: [],
        failNext: {},
        delays: {},
        pickedDirectory: null,
        transfer: null,
        visible: true,
      };
      let nextId = 0;
      const callbacks = new Map<number, (payload: unknown) => void>();
      const listeners = new Map<string, Set<number>>();
      let inSearch = true;
      function emit(event: string, payload?: unknown): void {
        if (event === "nav:search") inSearch = true;
        if (event === "nav:settings" || event === "nav:settings-section") inSearch = false;
        for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
      }
      function save(value: SolSettings): HostSettingsSnapshot {
        state.settings = {
          value,
          revision: state.settings.revision + 1,
          diagnostics: [],
          hotkey: { accelerator: value.hotkey, registered: true, error: null },
        };
        localStorage.setItem("sol-e2e-settings", JSON.stringify(state.settings));
        emit("settings:changed", state.settings);
        return state.settings;
      }
      const label = location.hash.includes("detached=1") ? "settings" : "main";
      window.__SOL_E2E__ = { state, emit };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
        unregisterListener: (event, id) => {
          listeners.get(event)?.delete(id);
          callbacks.delete(id);
        },
      };
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label }, currentWebview: { label, windowLabel: label } },
        transformCallback: (callback) => {
          callbacks.set(++nextId, callback);
          return nextId;
        },
        unregisterCallback: (id) => {
          callbacks.delete(id);
        },
        convertFileSrc: () => "/app-icon.png",
        invoke: async <T>(command: string, args: Record<string, unknown> = {}): Promise<T> => {
          state.calls.push({ command, args });
          const failure = state.failNext[command];
          delete state.failNext[command];
          const delay = state.delays[command];
          if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
          if (failure) throw failure;
          let result: unknown = null;
          switch (command) {
            case "backups_status":
              result = { queued: false, outcome: null, message: null, snapshotPath: null };
              break;
            case "plugin_shell_ready":
              break;
            case "plugin:event|listen": {
              const event = String(args.event);
              if (!listeners.has(event)) listeners.set(event, new Set());
              listeners.get(event)!.add(Number(args.handler));
              result = args.handler;
              break;
            }
            case "plugin:event|unlisten":
              listeners.get(String(args.event))?.delete(Number(args.eventId));
              break;
            case "plugin:event|emit":
            case "plugin:event|emit_to":
              emit(String(args.event), args.payload);
              break;
            case "plugin:window|inner_size":
              result = { width: 720, height: 760 };
              break;
            case "plugin:window|scale_factor":
              result = 1;
              break;
            case "plugin:window|is_visible":
              result = state.visible;
              break;
            case "plugin:window|is_maximized":
            case "plugin:window|is_always_on_top":
              result = false;
              break;
            case "settings_get":
              result = state.settings;
              break;
            case "workspace_status":
              result = {
                configured: true,
                account: null,
                enabled: false,
                auto: false,
                scopes: [],
                clipboardFiles: false,
                running: false,
                lastSyncAt: null,
                issues: [],
                issueCount: 0,
                pending: false,
                pendingAreas: [],
                error: null,
              };
              break;
            case "workspace_overview": {
              const overview = {
                devices: [
                  {
                    id: "desk",
                    name: "Windows 工作站",
                    platform: "Windows",
                    version: "0.1.0",
                    current: true,
                    lastSeenAt: Date.UTC(2026, 10, 28, 2, 30),
                  },
                  {
                    id: "laptop",
                    name: "MacBook Air",
                    platform: "macOS",
                    version: "0.1.0",
                    current: false,
                    lastSeenAt: Date.UTC(2026, 10, 27, 7, 45),
                  },
                ],
                usage: {
                  payloadBytes: 24576,
                  imageBytes: 12 * 1024 * 1024,
                  fileBytes: 512 * 1024,
                  attachmentQuota: 1024 * 1024 * 1024,
                  packageBytes: 196 * 1024 * 1024,
                  clipboardItems: 24,
                  imageLimit: 1024 * 1024,
                  packageLimit: 128 * 1024 * 1024,
                  recordCount: 42,
                  deviceRecordCount: 9,
                },
              };
              const section = args.section;
              if (section !== "usage" && section !== "devices")
                throw new Error("Missing overview section");
              result = { [section]: overview[section] };
              break;
            }
            case "workspace_adopt_device":
              result = { ok: true, seq: 10, copiedCount: 5 };
              break;
            case "workspace_remove_device":
              result = null;
              break;
            case "settings_save":
            case "settings_reset": {
              const request = args.request as {
                value: SolSettings;
                expectedRevision: number;
                scope: string;
              };
              if (request.expectedRevision !== state.settings.revision) {
                throw { code: "settings_conflict", message: "设置已在其他窗口更新" };
              }
              let value = request.value;
              if (command === "settings_reset") {
                value =
                  request.scope === "hotkey"
                    ? {
                        ...state.settings.value,
                        hotkey: defaults.hotkey,
                        quickActions: defaults.quickActions,
                      }
                    : {
                        ...defaults,
                        hotkey: state.settings.value.hotkey,
                        quickActions: state.settings.value.quickActions,
                      };
              }
              result = save(value);
              break;
            }
            case "settings_section_get":
              break;
            case "settings_transfer_get":
              result = state.transfer;
              state.transfer = null;
              break;
            case "settings_transfer":
              state.transfer = args.view as SettingsViewState;
              emit("nav:settings");
              break;
            case "search_candidates":
              result = { apps: state.apps, files: state.files };
              break;
            case "apps_list":
            case "apps_rescan":
              result = {
                count: state.apps.length,
                indexing: false,
                revision: 1,
                scannedAt: 1,
                error: null,
              };
              break;
            case "files_state":
            case "files_rescan":
              result = {
                roots: [],
                count: state.files.length,
                indexing: false,
                revision: 1,
                scannedAt: 1,
                error: null,
                truncated: false,
              };
              break;
            case "usage_list":
            case "plugins_commands":
              result = command === "plugins_commands" ? [] : state.usage;
              break;
            case "usage_remove":
              state.usage = state.usage.filter((record) => record.key !== args.key);
              break;
            case "pinned_list":
              result = state.pins;
              break;
            case "pinned_set": {
              const entry = args.entry as PinnedEntry;
              state.pins = state.pins.filter((pin) => pin.key !== entry.key);
              if (args.pinned) state.pins.push(entry);
              result = state.pins;
              break;
            }
            case "clipboard_latest":
            case "clipboard_read":
              result = state.clipboard;
              break;
            case "clipboard_write_text":
              state.clipboard.text = String(args.text);
              break;
            case "hotkey_set_recording":
              result = Boolean(args.active);
              break;
            case "window_search_geometry":
              result = 650;
              break;
            case "window_hide":
              state.visible = false;
              emit("window:hidden");
              break;
            case "window_show":
              state.visible = true;
              emit("window:shown");
              break;
            case "window_escape":
              if (inSearch) {
                state.visible = false;
                emit("window:hidden");
              } else {
                emit("nav:search");
              }
              break;
            case "window_search":
              emit("nav:search");
              break;
            case "window_show_settings":
              emit("nav:settings");
              break;
            case "commands_run":
              if (args.commandId === "sol:settings") emit("nav:settings");
              if (args.commandId === "sol:quick-center") emit("nav:settings-section", "shortcuts");
              if (args.commandId === "sol:about") emit("nav:settings-section", "about");
              if (args.commandId === "sol:copy-text") state.clipboard.text = String(args.query);
              break;
            case "pick_directory":
              result = state.pickedDirectory;
              break;
            case "app_info":
              result = {
                name: "Sol",
                version: "0.1.0",
                platform: "windows",
                configDir: "C:\\Sol E2E",
                logDir: "C:\\Sol E2E\\logs",
              };
              break;
            case "performance_metrics":
              result = {
                coldStartMs: 42,
                lastShowMs: 12,
                appIndexMs: 20,
                fileIndexMs: 10,
                usageCount: 0,
                residentMemoryBytes: 10485760,
              };
              break;
            case "diagnostics_export":
              result = { path: "C:\\Sol E2E\\diagnostics.zip" };
              break;
            case "maintenance_run":
              result = { action: args.action, ok: true, message: "完成", freedBytes: 0 };
              break;
            case "paths_inspect":
              result = (args.paths as string[]).map((path, index) => ({
                path,
                kind: "file",
                token: `token-${index}`,
              }));
              break;
            case "apps_icon":
            case "system_settings_icon":
            case "files_icon":
            case "file_icon":
            case "image_preview":
            case "apps_launch":
            case "files_open":
            case "files_reveal":
            case "reveal_target":
            case "open_url":
            case "notify_error":
            case "release_cached_asset":
            case "revoke_path_token":
              break;
            case "window_set_size":
              document.documentElement.style.width = `${Number(args.width)}px`;
              break;
            case "window_set_blur_suppressed":
            case "window_control":
            case "workspace_cancel_github":
            case "plugin:window|set_always_on_top":
            case "app_quit":
              break;
            default:
              throw new Error(`Unhandled e2e IPC command: ${command}`);
          }
          return structuredClone(result) as T;
        },
      };
    },
    { defaults: DEFAULT_SETTINGS, apps, files, settings },
  );
}

export const test = base.extend<{ settings: SolSettings }>({
  settings: [
    { ...DEFAULT_SETTINGS, animationsEnabled: false, autoPasteSeconds: 0 },
    { option: true },
  ],
  page: async ({ page, settings }, use) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await installHost(page, settings);
    await page.goto("/");
    await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeFocused();
    if (settings.displayMode === "aggregate") {
      await page.waitForFunction(() =>
        window.__SOL_E2E__.state.calls.some((call) => call.command === "search_candidates"),
      );
    }
    await use(page);
    expect(errors, "页面不应产生未处理的异常或未知 IPC 调用").toEqual([]);
  },
});

export async function calls(page: Page, command: string): Promise<IpcCall[]> {
  return page.evaluate(
    (command) => window.__SOL_E2E__.state.calls.filter((call) => call.command === command),
    command,
  );
}

export async function emitHost(page: Page, event: string, payload?: unknown): Promise<void> {
  await page.evaluate(({ event, payload }) => window.__SOL_E2E__.emit(event, payload), {
    event,
    payload,
  });
}

export async function savedSettings(page: Page): Promise<SolSettings> {
  return page.evaluate(() => window.__SOL_E2E__.state.settings.value);
}

export { expect };
