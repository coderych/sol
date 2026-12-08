import { host } from "./api/host.js";
import { commands } from "./api/commands.js";
import { lifecycle } from "./api/lifecycle.js";
import { ui } from "./api/ui.js";
import { window } from "./api/window.js";
import { settings } from "./api/settings.js";
import { storage } from "./api/storage.js";
import { files } from "./api/files.js";
import { developer } from "./api/developer.js";
import { notification } from "./api/notification.js";
import { icons } from "./api/icons.js";
import { assets } from "./api/assets.js";
import { clipboard } from "./api/clipboard.js";
import { network } from "./api/network.js";
import { http } from "./api/http.js";
import { process } from "./api/process.js";
import { workspace } from "./api/workspace.js";
import { system } from "./api/system.js";
import { ocr } from "./api/ocr.js";
import { log } from "./api/log.js";

export const sol = {
  host,
  commands,
  lifecycle,
  ui,
  window,
  settings,
  storage,
  files,
  developer,
  notification,
  icons,
  assets,
  clipboard,
  network,
  http,
  process,
  workspace,
  system,
  ocr,
  log,
};
export type * from "@sol/core";
// `export type *` 在打包出的 .d.mts 中不会被 TypeScript 展开（skipLibCheck 下尤其明显），
// 插件实际用到的 core 契约必须在此显式列出，否则会报「has no exported member」。
export type {
  ClipboardHistoryItem,
  EditorInstallHelp,
  HistoryQuery,
  HttpAuth,
  HttpRequest,
  HttpResponse,
  InvocationContext,
  JsonObject,
  JsonValue,
  NetworkInterface,
  OpenWorkspaceRequest,
  PathItem,
  PluginWindowState,
  ProcessEntry,
  ProcessQuery,
  RecentWorkspace,
  RecentWorkspacesResult,
  Unsubscribe,
  WorkspaceSource,
  WorkspaceWarning,
} from "@sol/core";
export { SolError } from "./core/errors.js";
export type * from "./api/host.js";
export type * from "./api/commands.js";
export type * from "./api/lifecycle.js";
export type * from "./api/ui.js";
export type * from "./api/window.js";
export type * from "./api/settings.js";
export type * from "./api/storage.js";
export type * from "./api/files.js";
export type * from "./api/developer.js";
export type * from "./api/notification.js";
export type * from "./api/icons.js";
export type * from "./api/assets.js";
export type * from "./api/clipboard.js";
export type * from "./api/network.js";
export type * from "./api/http.js";
export type * from "./api/process.js";
export type * from "./api/system.js";
export type * from "./api/ocr.js";
export type * from "./api/log.js";
