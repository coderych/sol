/** 宿主可读取最近工作区的编辑器来源。 */
export type WorkspaceSource = "vscode" | "vscode-insiders" | "idea";

/** 编辑器最近工作区；openedAt 来自工作区记录时间，IDEA 按列表顺序返回。 */
export interface RecentWorkspace {
  source: WorkspaceSource;
  sourceName: string;
  name: string;
  path: string;
  openedAt?: number;
}

/** 某个来源的扫描失败原因；不计为整体失败。 */
export interface WorkspaceWarning {
  source: WorkspaceSource;
  message: string;
}

export interface RecentWorkspacesResult {
  items: RecentWorkspace[];
  warnings: WorkspaceWarning[];
}

export interface OpenWorkspaceRequest {
  source: WorkspaceSource;
  path: string;
  /** 是否强制用编辑器的新窗口打开；默认 true，避免复用当前窗口覆盖已有项目。 */
  newWindow?: boolean;
}

/**
 * 编辑器启动命令缺失时的可操作指引，随 `EDITOR_NOT_FOUND` 错误放在 `SolError.details` 中。
 * 插件应把它展示为可见提示，而不是只弹一条一闪而过的通知。
 */
export interface EditorInstallHelp {
  source: WorkspaceSource;
  /** 编辑器产品名，例如「VS Code」。 */
  editor: string;
  /** 需要安装的命令行命令，例如 `code` / `code-insiders` / `idea`。 */
  command: string;
  /** 失败原因标识：命令缺失或已找到命令但启动失败。 */
  reason: "editor-command-missing" | "editor-launch-failed";
  title: string;
  hint: string;
  /** 按当前平台给出的安装步骤，逐条展示。 */
  steps: string[];
  /** 官方文档链接，纯展示用。 */
  docsUrl: string;
}
