import type {
  CallOptions,
  FileEntry,
  FileSaveOptions,
  FileSelectOptions,
  PathItem,
} from "@sol/core";
import { call, callBinary } from "../core/bridge.js";
import { uiCall } from "../core/call.js";

export interface FileRestoreOptions {
  displayPath: string;
  /** 需要写入权限时必须为 true；仅当用户此前授予过读写时才会成功。 */
  write?: boolean;
}

export interface FilesAPI {
  select(options: FileSelectOptions, call?: CallOptions): Promise<PathItem[]>;
  /** 打开保存文件对话框并签发可写路径令牌；用户取消返回 null。 */
  selectSave(options: FileSaveOptions, call?: CallOptions): Promise<PathItem | null>;
  /** 凭宿主授权记忆恢复此前选择过的路径；失败表示需要重新选择。 */
  restore(options: FileRestoreOptions, call?: CallOptions): Promise<PathItem>;
  list(pathToken: string, relativePath: string, options?: CallOptions): Promise<FileEntry[]>;
  readText(pathToken: string, relativePath: string, options?: CallOptions): Promise<string>;
  /** 以原始字节流读取获准文件（适用于图片、PDF、音视频及其他二进制资源，上限 16 MiB）。 */
  readBinary(pathToken: string, relativePath: string, options?: CallOptions): Promise<Uint8Array>;
  writeText(
    pathToken: string,
    relativePath: string,
    text: string,
    overwrite: boolean,
    options?: CallOptions,
  ): Promise<void>;
  /** 在已授权目录内新建子目录。 */
  mkdir(pathToken: string, relativePath: string, options?: CallOptions): Promise<void>;
  remove(pathToken: string, relativePath: string, options?: CallOptions): Promise<void>;
  /** 使用系统默认应用打开已授权文件或目录。 */
  open(pathToken: string, options?: CallOptions): Promise<void>;
  /** 将已授权文件或目录移入系统回收站。 */
  trash(pathToken: string, relativePath: string, options?: CallOptions): Promise<void>;
  reveal(pathToken: string, options?: CallOptions): Promise<void>;
}

export const files: FilesAPI = {
  select: (options, callOptions) => uiCall("files.select", { options }, callOptions),
  selectSave: (options, callOptions) => uiCall("files.selectSave", { options }, callOptions),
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
  readBinary: (pathToken, relativePath, options) =>
    callBinary("files.readBinary", { pathToken, relativePath }, new Uint8Array(), options),
  writeText: (pathToken, relativePath, text, overwrite, options) =>
    call("files.writeText", { pathToken, relativePath, text, overwrite }, options),
  mkdir: (pathToken, relativePath, options) =>
    call("files.mkdir", { pathToken, relativePath }, options),
  remove: (pathToken, relativePath, options) =>
    call("files.remove", { pathToken, relativePath }, options),
  open: (pathToken, options) => call("files.open", { pathToken }, options),
  trash: (pathToken, relativePath, options) =>
    call("files.trash", { pathToken, relativePath }, options),
  reveal: (pathToken, options) => call("files.reveal", { pathToken }, options),
};
