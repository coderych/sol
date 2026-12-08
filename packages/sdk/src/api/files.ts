import type { CallOptions, FileEntry, PathItem, FileSelectOptions } from "@sol/core";
import { call } from "../core/bridge.js";
import { uiCall } from "../core/call.js";

export interface FileRestoreOptions {
  displayPath: string;
  /** 需要写入权限时必须为 true；仅当用户此前授予过读写时才会成功。 */
  write?: boolean;
}

export interface FilesAPI {
  select(options: FileSelectOptions, call: CallOptions): Promise<PathItem[]>;
  /** 凭宿主授权记忆恢复此前选择过的路径；失败表示需要重新选择。 */
  restore(options: FileRestoreOptions, call: CallOptions): Promise<PathItem>;
  list(pathToken: string, relativePath: string, options: CallOptions): Promise<FileEntry[]>;
  readText(pathToken: string, relativePath: string, options: CallOptions): Promise<string>;
  writeText(
    pathToken: string,
    relativePath: string,
    text: string,
    overwrite: boolean,
    options: CallOptions,
  ): Promise<void>;
  remove(pathToken: string, relativePath: string, options: CallOptions): Promise<void>;
  reveal(pathToken: string, options: CallOptions): Promise<void>;
}

export const files: FilesAPI = {
  select: (options, callOptions) => uiCall("files.select", { options }, callOptions),
  restore: (options, callOptions) =>
    call(
      "files.restore",
      { displayPath: options.displayPath, write: options.write ?? false },
      callOptions,
    ),
  list: (pathToken, relativePath, options) =>
    call("files.list", { pathToken, relativePath }, options),
  readText: (pathToken, relativePath, options) =>
    call("files.readText", { pathToken, relativePath }, options),
  writeText: (pathToken, relativePath, text, overwrite, options) =>
    call("files.writeText", { pathToken, relativePath, text, overwrite }, options),
  remove: (pathToken, relativePath, options) =>
    call("files.remove", { pathToken, relativePath }, options),
  reveal: (pathToken, options) => call("files.reveal", { pathToken }, options),
};
