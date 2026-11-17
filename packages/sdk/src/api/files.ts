import type { CallOptions, PathItem, FileSelectOptions } from "@sol/core";
import { call } from "../core/bridge.js";
import { uiCall } from "../core/call.js";

export interface FilesAPI {
  select(options: FileSelectOptions, call: CallOptions): Promise<PathItem[]>;
  readText(pathToken: string, relativePath: string, options: CallOptions): Promise<string>;
  writeText(
    pathToken: string,
    relativePath: string,
    text: string,
    overwrite: boolean,
    options: CallOptions,
  ): Promise<void>;
  reveal(pathToken: string, options: CallOptions): Promise<void>;
}

export const files: FilesAPI = {
  select: (options, callOptions) => uiCall("files.select", { options }, callOptions),
  readText: (pathToken, relativePath, options) =>
    call("files.readText", { pathToken, relativePath }, options),
  writeText: (pathToken, relativePath, text, overwrite, options) =>
    call("files.writeText", { pathToken, relativePath, text, overwrite }, options),
  reveal: (pathToken, options) => call("files.reveal", { pathToken }, options),
};
