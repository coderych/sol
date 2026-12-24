export interface DirectoryNode {
  kind: "directory";
  name: string;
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

export interface ListingEntry {
  name: string;
  kind: "file" | "directory";
  size?: number;
}

const TEMP_OR_BUILD_DIRS = new Set([
  "node_modules",
  ".git",
  ".svn",
  ".hg",
  "target",
  "dist",
  "build",
  "out",
  "tmp",
  "temp",
  ".tmp",
  ".temp",
  ".cache",
  ".next",
  ".nuxt",
  ".output",
  ".vite",
  "__pycache__",
  ".venv",
  "venv",
  ".idea",
  ".vscode",
  "coverage",
  "releases",
]);

export function shouldSkipSearchDirectory(name: string): boolean {
  return TEMP_OR_BUILD_DIRS.has(name.toLowerCase());
}

/** 临时/缓存/构建产物目录，在文件树中以斜体与弱化样式区分源码目录。 */
export function isTempDirectoryName(name: string): boolean {
  const lower = name.toLowerCase();
  return TEMP_OR_BUILD_DIRS.has(lower) || lower.startsWith("tmp-") || lower.endsWith(".tmp");
}

export function isVisibleTreeEntry(entry: ListingEntry, showHidden: boolean): boolean {
  if (showHidden) return true;
  return !entry.name.startsWith(".");
}

export function joinRelativePath(parent: string, name: string): string {
  return parent ? `${parent}/${name}` : name;
}

export function parentDirectory(relativePath: string): string {
  const idx = relativePath.lastIndexOf("/");
  return idx < 0 ? "" : relativePath.slice(0, idx);
}

export function pathSeparator(displayPath: string): string {
  return displayPath.includes("\\") ? "\\" : "/";
}

export function joinDisplayPath(root: string, relative: string, separator: string): string {
  const trimmed = root.replace(/[\\/]+$/, "");
  if (!relative) return root;
  const nativeRel = separator === "\\" ? relative.replace(/\//g, "\\") : relative;
  return `${trimmed}${separator}${nativeRel}`;
}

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
    return {
      kind: "file",
      name: entry.name,
      path,
      size: entry.size,
    } satisfies FileNode;
  });
}

export function sortNodes(nodes: TreeNode[]): TreeNode[] {
  return [...nodes].sort((left, right) => {
    if (left.kind !== right.kind) return left.kind === "directory" ? -1 : 1;
    return left.name.toLowerCase().localeCompare(right.name.toLowerCase());
  });
}

const INVALID_FILE_CHARS = /[\\/:*?"<>|]/;
const RESERVED_FILE_NAME = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\..*)?$/i;

export function validateNewFileName(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return "文件名不能为空";
  if (trimmed === "." || trimmed === "..") return "文件名无效";
  if (INVALID_FILE_CHARS.test(trimmed)) return '文件名不能包含 \\ / : * ? " < > |';
  if (RESERVED_FILE_NAME.test(trimmed)) return "该文件名是系统保留名";
  for (let i = 0; i < trimmed.length; i += 1) {
    if (trimmed.charCodeAt(i) < 32) return "文件名包含非法控制字符";
  }
  return null;
}

export function findTreeNode(nodes: TreeNode[], targetPath: string): TreeNode | null {
  for (const node of nodes) {
    if (node.path === targetPath) return node;
    if (node.kind === "directory" && node.children) {
      const found = findTreeNode(node.children, targetPath);
      if (found) return found;
    }
  }
  return null;
}
