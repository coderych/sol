import { sortNodes, type TreeNode } from "./workspace.js";

/** 笔记库落在插件私有文件区，键统一以 `notes/` 开头。 */
export const NOTES_PREFIX = "notes/";
/** 空分组没有笔记文件，用标记文件让目录本身持久化。 */
export const GROUP_MARKER = ".group";

const INVALID_NAME = /[\\/:*?"<>|]/;
const RESERVED_NAME = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;

/** 文件名去掉 `.md` 后作为笔记标题展示。 */
export function noteTitle(fileName: string): string {
  return fileName.replace(/\.md$/i, "");
}

/** 新建笔记时容忍用户输入 `.md`，统一去掉后再存。 */
export function normalizeNoteName(raw: string): string {
  return raw.trim().replace(/\.md$/i, "").trim();
}

/**
 * 校验分组或笔记名称：返回中文错误文案，合法时返回 null。
 * 名称直接作为文件/目录名，需避开 Windows 保留字符与保留设备名。
 */
export function validateEntryName(raw: string): string | null {
  const name = normalizeNoteName(raw);
  if (!name) return "名称不能为空";
  if (name.length > 60) return "名称不能超过 60 个字符";
  if (name.startsWith(".")) return "名称不能以点开头";
  if (INVALID_NAME.test(name)) return '名称不能包含 \\ / : * ? " < > |';
  if (/[. ]$/.test(name)) return "名称不能以空格或点结尾";
  if (RESERVED_NAME.test(name)) return "该名称是系统保留名";
  return null;
}

/** 笔记文件键；`groupPath` 为空表示放在库根目录。 */
export function noteKey(groupPath: string, name: string): string {
  const fileName = `${normalizeNoteName(name)}.md`;
  return `${NOTES_PREFIX}${groupPath ? `${groupPath}/` : ""}${fileName}`;
}

/** 分组标记文件键，用于让空分组也能出现在树里。 */
export function groupMarkerKey(groupPath: string): string {
  return `${NOTES_PREFIX}${groupPath ? `${groupPath}/` : ""}${GROUP_MARKER}`;
}

/** 判断键是否位于某个分组之下（不含该分组本身）。 */
export function isUnderGroup(key: string, groupPath: string): boolean {
  return key.startsWith(`${NOTES_PREFIX}${groupPath}/`);
}

/** 把分组路径前缀替换成新前缀，用于重命名分组时同步打开中的标签。 */
export function replaceGroupPrefix(relativePath: string, from: string, to: string): string {
  if (relativePath === from) return to;
  if (!relativePath.startsWith(`${from}/`)) return relativePath;
  return `${to}${relativePath.slice(from.length)}`;
}

interface DirectoryDraft {
  name: string;
  path: string;
  groups: Map<string, DirectoryDraft>;
  notes: Array<{ name: string; path: string }>;
}

/**
 * 由插件私有文件区的键构建笔记树。
 * 目录由子文件反推，空目录靠 `.group` 标记保留；顶层分组默认展开。
 */
export function buildLibraryTree(keys: string[], expanded: Set<string> = new Set()): TreeNode[] {
  const root: DirectoryDraft = { name: "", path: "", groups: new Map(), notes: [] };

  const ensureDirectory = (segments: string[]): DirectoryDraft => {
    let current = root;
    let path = "";
    for (const segment of segments) {
      path = path ? `${path}/${segment}` : segment;
      let next = current.groups.get(segment);
      if (!next) {
        next = { name: segment, path, groups: new Map(), notes: [] };
        current.groups.set(segment, next);
      }
      current = next;
    }
    return current;
  };

  for (const key of keys) {
    if (!key.startsWith(NOTES_PREFIX)) continue;
    const relative = key.slice(NOTES_PREFIX.length);
    if (!relative) continue;
    const segments = relative.split("/");
    if (segments.some((segment) => !segment)) continue;
    const fileName = segments[segments.length - 1]!;
    const directories = segments.slice(0, -1);
    if (fileName === GROUP_MARKER) {
      ensureDirectory(directories);
      continue;
    }
    if (!/\.md$/i.test(fileName)) continue;
    ensureDirectory(directories).notes.push({ name: noteTitle(fileName), path: relative });
  }

  const convert = (directory: DirectoryDraft, depth: number): TreeNode[] => {
    const groups: TreeNode[] = [...directory.groups.values()].map((group) => ({
      kind: "directory",
      name: group.name,
      path: group.path,
      children: convert(group, depth + 1),
      expanded: expanded.size ? expanded.has(group.path) : depth === 0,
      loading: false,
      error: "",
    }));
    const notes: TreeNode[] = directory.notes.map((note) => ({
      kind: "file",
      name: note.name,
      path: note.path,
    }));
    return sortNodes([...groups, ...notes]);
  };

  return convert(root, 0);
}

/** 收集当前笔记树的展开分组，重载前保存、重建后恢复。 */
export function expandedGroups(nodes: TreeNode[], result: Set<string> = new Set()): Set<string> {
  for (const node of nodes) {
    if (node.kind !== "directory") continue;
    if (node.expanded) result.add(node.path);
    if (node.children) expandedGroups(node.children, result);
  }
  return result;
}

/** 统计分组下的笔记数量，删除确认时展示影响范围。 */
export function countNotes(nodes: TreeNode[], groupPath: string): number {
  let total = 0;
  const walk = (list: TreeNode[], inside: boolean): void => {
    for (const node of list) {
      if (node.kind === "file") {
        if (inside) total += 1;
        continue;
      }
      walk(node.children ?? [], inside || node.path === groupPath);
    }
  };
  walk(nodes, false);
  return total;
}

/** 在树里按路径查找节点。 */
export function findNode(nodes: TreeNode[], path: string): TreeNode | null {
  for (const node of nodes) {
    if (node.path === path) return node;
    if (node.kind === "directory" && node.children) {
      const found = findNode(node.children, path);
      if (found) return found;
    }
  }
  return null;
}

/** 判断 path 是否位于 group 之下（含自身）。 */
export function isWithin(path: string, group: string): boolean {
  return !group || path === group || path.startsWith(`${group}/`);
}

/** 把路径挂到目标分组下，保留自身文件名；target 为空表示根目录。 */
export function reparentPath(path: string, target: string): string {
  const name = path.split("/").pop() ?? path;
  return target ? `${target}/${name}` : name;
}

/** 生成不冲突的名称：base、base 2、base 3…… */
export function nextAvailableName(base: string, exists: (name: string) => boolean): string {
  if (!exists(base)) return base;
  for (let index = 2; index <= 999; index += 1) {
    const candidate = `${base} ${index}`;
    if (!exists(candidate)) return candidate;
  }
  return `${base} ${Date.now()}`;
}
