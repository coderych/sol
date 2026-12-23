/** 文件树模型：目录节点在展开时才填充 children，避免一次读取整棵目录树。 */
export interface DirectoryNode {
  kind: "directory";
  name: string;
  /** 相对获准根的路径，统一用 `/` 分隔，可直接作为 files.list 的 relativePath。 */
  path: string;
  children: TreeNode[] | null;
  expanded: boolean;
  loading: boolean;
  error: string;
}

export interface FileNode {
  kind: "file";
  name: string;
  path: string;
  size?: number;
}

export type TreeNode = DirectoryNode | FileNode;

/** files.list 返回的条目形状，插件侧只依赖这三个字段。 */
export interface ListingEntry {
  name: string;
  kind: "file" | "directory";
  size?: number;
}

/** 文件夹内允许展示和打开的 Markdown 扩展名。 */
const MARKDOWN_EXTENSIONS = new Set(["md", "markdown", "mdx", "mkd", "mdown"]);

/** 按扩展名判断是否为 Markdown 文件。 */
export function isDocumentFile(name: string): boolean {
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return false;
  return MARKDOWN_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

/**
 * 侧栏只展示目录与 Markdown 文件，隐藏点开头的隐藏项。
 * 目录始终可见，否则子目录里的 Markdown 文件没有入口。
 */
export function isVisibleEntry(entry: ListingEntry): boolean {
  if (entry.kind === "directory") return !entry.name.startsWith(".");
  if (entry.name.startsWith(".")) return false;
  return isDocumentFile(entry.name);
}

/** 拼接相对获准根的路径；根目录下直接返回文件名。 */
export function joinRelativePath(parent: string, name: string): string {
  return parent ? `${parent}/${name}` : name;
}

/** 把 files.list 的条目转成树节点，目录排序由宿主完成，这里保持返回顺序。 */
export function createNodes(entries: ListingEntry[], parent: string): TreeNode[] {
  return entries.map((entry) => {
    const path = joinRelativePath(parent, entry.name);
    if (entry.kind === "directory") {
      return {
        kind: "directory",
        name: entry.name,
        path,
        children: null,
        expanded: false,
        loading: false,
        error: "",
      } satisfies DirectoryNode;
    }
    return { kind: "file", name: entry.name, path, size: entry.size } satisfies FileNode;
  });
}

/** 从展示路径推断分隔符；宿主返回的 displayPath 是本地原生形式。 */
export function pathSeparator(displayPath: string): string {
  return displayPath.includes("\\") ? "\\" : "/";
}

/** 把相对路径拼到工作区展示路径后，用于标签去重与状态栏展示。 */
export function joinDisplayPath(root: string, relative: string, separator: string): string {
  const trimmed = root.replace(/[\\/]+$/, "");
  return relative ? `${trimmed}${separator}${relative}` : root;
}

export interface DocumentStats {
  /** 行数，空文档也计 1 行。 */
  lines: number;
  /** 中日韩按字计，其余按连续字母数字串计。 */
  words: number;
  /** 非空白字符数。 */
  characters: number;
}

const CJK_PATTERN = /[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af]/g;
const LATIN_PATTERN = /[A-Za-z0-9_'-]+/g;
const INLINE_DATA_IMAGE_PATTERN = /data:image\/[^)\s"']+/g;

/** 统计行数、字数与非空白字符数，供状态栏展示；自动剥离大体积内联 base64 图片避免卡顿与虚高计数。 */
export function documentStats(text: string): DocumentStats {
  const cleaned = text.includes("data:image/") ? text.replace(INLINE_DATA_IMAGE_PATTERN, "") : text;
  const lines = cleaned ? cleaned.split("\n").length : 1;
  const cjk = cleaned.match(CJK_PATTERN)?.length ?? 0;
  const latin = cleaned.match(LATIN_PATTERN)?.length ?? 0;
  const characters = cleaned.replace(/\s/g, "").length;
  return { lines, words: cjk + latin, characters };
}

/**
 * 校验新建文件的名称：只允许当前目录内的单层文件名，缺少文本扩展名时补 `.md`。
 * 返回 null 表示应拒绝并提示用户。
 */
export function normalizeNewFileName(input: string): string | null {
  const trimmed = input.trim();
  if (!trimmed || trimmed === "." || trimmed === "..") return null;
  if (/[\\/]/.test(trimmed)) return null;
  for (let index = 0; index < trimmed.length; index += 1) {
    if (trimmed.charCodeAt(index) < 32) return null;
  }
  const dot = trimmed.lastIndexOf(".");
  // 没有扩展名或扩展名不是可编辑文本（例如「v1.2」）时按 Markdown 补全。
  if (dot <= 0 || dot === trimmed.length - 1 || !isDocumentFile(trimmed)) return `${trimmed}.md`;
  return trimmed;
}

/** 目录内的节点排序：目录优先，再按名称忽略大小写比较（与宿主 files.list 一致）。 */
export function sortNodes(nodes: TreeNode[]): TreeNode[] {
  return [...nodes].sort((left, right) => {
    if (left.kind !== right.kind) return left.kind === "directory" ? -1 : 1;
    return left.name.localeCompare(right.name, undefined, { sensitivity: "base", numeric: true });
  });
}

/**
 * 把文档内的相对链接解析成相对工作区根的路径。
 * 只处理同目录/子目录的文档链接，绝对路径、协议链接和越出根目录的 `..` 返回 null。
 */
export function resolveRelativePath(baseDir: string, href: string): string | null {
  const withoutHash = href.split("#")[0] ?? "";
  const withoutQuery = withoutHash.split("?")[0] ?? "";
  let decoded = withoutQuery.trim();
  try {
    decoded = decodeURI(decoded);
  } catch {
    // 非法百分号编码按原样处理，后续读取失败会给出提示。
  }
  const normalized = decoded.replace(/\\/g, "/");
  if (!normalized || /^[a-z][a-z0-9+.-]*:/i.test(normalized) || normalized.startsWith("/")) {
    return null;
  }
  const segments = baseDir ? baseDir.split("/").filter(Boolean) : [];
  for (const part of normalized.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (!segments.length) return null;
      segments.pop();
      continue;
    }
    segments.push(part);
  }
  return segments.length ? segments.join("/") : null;
}

/** 行号（0 基）转成文本偏移，用于把光标定位到标题所在行。 */
export function lineStartOffset(text: string, line: number): number {
  if (line <= 0) return 0;
  let offset = 0;
  for (let index = 0; index < line; index += 1) {
    const next = text.indexOf("\n", offset);
    if (next < 0) return text.length;
    offset = next + 1;
  }
  return offset;
}

/** 文本偏移转成 1 基的行列号，供状态栏显示。 */
export function offsetToPosition(text: string, offset: number): { line: number; column: number } {
  const clamped = Math.min(Math.max(offset, 0), text.length);
  const before = text.slice(0, clamped);
  const line = before.split("\n").length;
  const column = clamped - (before.lastIndexOf("\n") + 1) + 1;
  return { line, column };
}

/**
 * 校验外部文件夹里新建的文件名：保留用户输入的扩展名，
 * 只拒绝路径分隔符、系统非法字符与保留设备名。
 */
export function validateFileName(raw: string): string | null {
  const name = raw.trim();
  if (!name) return "文件名不能为空";
  if (name.length > 120) return "文件名不能超过 120 个字符";
  if (/[\\/:*?"<>|]/.test(name)) return '文件名不能包含 \\ / : * ? " < > |';
  if (name === "." || name === "..") return "文件名无效";
  if (/[. ]$/.test(name)) return "文件名不能以空格或点结尾";
  if (/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\..*)?$/i.test(name)) return "该名称是系统保留名";
  return null;
}
