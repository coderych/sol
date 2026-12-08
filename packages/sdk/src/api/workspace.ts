import type { CallOptions, OpenWorkspaceRequest, RecentWorkspacesResult } from "@sol/core";
import { call } from "../core/bridge.js";

export interface WorkspaceAPI {
  /** 读取编辑器的最近工作区；单个来源失败时通过 warnings 返回。 */
  recent(options?: CallOptions): Promise<RecentWorkspacesResult>;
  /** 用对应编辑器打开工作区；默认强制新窗口。路径不存在或编辑器不可用时 reject，后者为 EDITOR_NOT_FOUND 且 details 携带安装指引。 */
  open(request: OpenWorkspaceRequest, options?: CallOptions): Promise<void>;
}

export const workspace: WorkspaceAPI = {
  recent: (options) => call("workspace.recent", {}, options),
  open: (request, options) =>
    call(
      "workspace.open",
      {
        source: request.source,
        path: request.path,
        newWindow: request.newWindow ?? true,
      },
      options,
    ),
};
