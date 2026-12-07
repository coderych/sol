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

export function groupWorkspaces(
  items: readonly RecentWorkspace[],
): Array<{ source: WorkspaceSource; label: string; items: RecentWorkspace[] }> {
  const groups: Array<{ source: WorkspaceSource; label: string; items: RecentWorkspace[] }> = [];
  for (const item of items) {
    const existing = groups.find((group) => group.source === item.source);
    if (existing) existing.items.push(item);
    else groups.push({ source: item.source, label: sourceLabel(item.source), items: [item] });
  }
  return groups;
}

/** 转换成资源管理器同款 file URI，供列表副标题展示。 */
export function fileUri(path: string): string {
  const normalized = path.replace(/\\/g, "/");
  const prefix = normalized.startsWith("/") ? "file://" : "file:///";
  return prefix + encodeURI(normalized).replace(/#/g, "%23").replace(/\?/g, "%3F");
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

export function relativeTime(stamp: number | undefined, now: number): string {
  if (!stamp) return "";
  const diff = Math.max(0, now - stamp);
  const minutes = Math.floor(diff / 60_000);
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} 天前`;
  const date = new Date(stamp);
  return `${date.getMonth() + 1}/${date.getDate()}`;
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

export function scopeLabel(scope: WorkspaceScope): string {
  if (scope === "vscode") return "VS Code";
  return "IntelliJ IDEA";
}

/**
 * 从 `EDITOR_NOT_FOUND` 错误里取出宿主给的安装指引。
 * details 是跨进程 JSON，字段可能缺失或被旧宿主改成别的形状；只有结构完整才渲染，
 * 否则退回普通错误提示，避免把任意失败都误报成「请安装命令」。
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
