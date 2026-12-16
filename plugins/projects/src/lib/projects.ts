import type { EditorInstallHelp, JsonValue, RecentWorkspace, WorkspaceSource } from "@sol/sdk";

export interface WorkspacePreferences {
  showVscode: boolean;
  showIdea: boolean;
  maxItems: number;
  /** 打开项目时强制使用编辑器新窗口，避免覆盖当前工作区。 */
  openInNewWindow: boolean;
}

/** 从设置快照构造偏好；缺失或非法值回退到安全默认值，新窗口默认开启。 */
export function readWorkspacePreferences(values: Record<string, JsonValue>): WorkspacePreferences {
  return {
    showVscode: values.showVscode !== false,
    showIdea: values.showIdea !== false,
    maxItems:
      typeof values.maxItems === "number" ? Math.min(100, Math.max(10, values.maxItems)) : 50,
    openInNewWindow: values.openInNewWindow !== false,
  };
}

/** 页面级来源范围；vscode 同时包含 Insiders。入口指令只有 vscode 与 idea。 */
export type WorkspaceScope = "vscode" | "idea";

const SOURCE_LABELS: Record<WorkspaceSource, string> = {
  vscode: "VS Code",
  "vscode-insiders": "VS Code Insiders",
  idea: "IntelliJ IDEA",
};

export function sourceLabel(source: WorkspaceSource): string {
  return SOURCE_LABELS[source] ?? source;
}

export function sourceAvailable(
  source: WorkspaceSource,
  preferences: WorkspacePreferences,
): boolean {
  if (source === "idea") return preferences.showIdea;
  return preferences.showVscode;
}

export function inScope(source: WorkspaceSource, scope: WorkspaceScope): boolean {
  if (scope === "idea") return source === "idea";
  return source === "vscode" || source === "vscode-insiders";
}

export function filterWorkspaces(
  items: readonly RecentWorkspace[],
  preferences: WorkspacePreferences,
  query: string,
  scope: WorkspaceScope,
): RecentWorkspace[] {
  const text = query.trim().toLowerCase();
  return items
    .filter((item) => sourceAvailable(item.source, preferences) && inScope(item.source, scope))
    .filter(
      (item) =>
        !text || item.name.toLowerCase().includes(text) || item.path.toLowerCase().includes(text),
    )
    .slice(0, preferences.maxItems);
}

/** 中间省略路径，保留盘符/根目录与最后两级，便于区分同名项目。 */
export function shortPath(path: string, limit = 68): string {
  if (path.length <= limit) return path;
  const parts = path.split(/[\\/]/).filter(Boolean);
  const tail = parts.slice(-2).join("/");
  const head = parts.slice(0, 2).join("/");
  const candidate = `${head}/…/${tail}`;
  return candidate.length <= limit ? candidate : `…/${tail}`;
}

/** 去掉「vsc」「idea」等触发词，剩余内容作为 subInput 搜索词。 */
export function stripWorkspaceTrigger(query: string): string {
  const text = query.trim();
  if (!text) return "";
  const lower = text.toLowerCase();
  const triggers = ["vscode", "intellij", "vsc", "idea", "ij"];
  for (const trigger of triggers) {
    if (!lower.startsWith(trigger)) continue;
    const rest = text.slice(trigger.length);
    if (!rest) return "";
    if (/^[\s:：]/.test(rest)) return rest.replace(/^[\s:：]+/, "");
  }
  return text;
}

/**
 * 从 `EDITOR_NOT_FOUND` 错误里取出宿主给的安装指引。
 * 只有字段结构完整时才渲染指引卡片，否则退回普通错误提示。
 */
export function parseEditorHelp(error: unknown): EditorInstallHelp | null {
  if (typeof error !== "object" || error === null) return null;
  const candidate = error as { code?: unknown; details?: unknown };
  if (candidate.code !== "EDITOR_NOT_FOUND") return null;
  if (typeof candidate.details !== "object" || candidate.details === null) return null;
  const details = candidate.details as Record<string, unknown>;
  const { source, editor, command, reason, title, hint, steps, docsUrl } = details;
  const validSource = source === "vscode" || source === "vscode-insiders" || source === "idea";
  const validReason = reason === "editor-command-missing" || reason === "editor-launch-failed";
  if (!validSource || !validReason) return null;
  if (
    typeof editor !== "string" ||
    typeof command !== "string" ||
    !command ||
    typeof title !== "string" ||
    typeof hint !== "string"
  )
    return null;
  if (!Array.isArray(steps) || !steps.length || !steps.every((step) => typeof step === "string"))
    return null;
  if (typeof docsUrl !== "string" || !docsUrl.startsWith("https://")) return null;
  return {
    source: source as WorkspaceSource,
    editor,
    command,
    reason: reason as EditorInstallHelp["reason"],
    title,
    hint,
    steps: steps as string[],
    docsUrl,
  };
}

/** 把提示拼成可复制的纯文本，方便用户粘到终端或发给同事。 */
export function editorHelpText(help: EditorInstallHelp): string {
  return [
    help.title,
    help.hint,
    ...help.steps.map((step: string, index: number) => `${index + 1}. ${step}`),
    `需要安装的命令：${help.command}`,
    `官方文档：${help.docsUrl}`,
  ].join("\n");
}
