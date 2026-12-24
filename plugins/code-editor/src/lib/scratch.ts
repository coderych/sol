export const SCRATCH_PREFIX = "scratch/";
export const SCRATCH_INDEX_KEY = "editor:scratchpads";
export const SCRATCH_GROUP_KEY = "editor:scratch-groups";
export const WORKSPACE_LIST_KEY = "editor:workspaces";
export const SESSION_STATE_KEY = "editor:session";

export interface ScratchGroupRecord {
  id: string;
  name: string;
  parentId: string | null;
  updatedAt: number;
}

export interface ScratchpadRecord {
  id: string;
  title: string;
  languageId: string;
  /** 最近一次按正文自动识别出的语言 ID，用于未打开时也在侧栏展示对应图标与语言标记。 */
  detectedLanguageId?: string;
  groupId: string | null;
  updatedAt: number;
}

export interface ScratchGroupNode {
  kind: "group";
  id: string;
  name: string;
  parentId: string | null;
  expanded: boolean;
  children: ScratchTreeNode[];
}

export interface ScratchDraftNode {
  kind: "draft";
  id: string;
  title: string;
  groupId: string | null;
  record: ScratchpadRecord;
}

export type ScratchTreeNode = ScratchGroupNode | ScratchDraftNode;

export interface PersistedWorkspace {
  displayPath: string;
  name: string;
}

export interface PersistedSession {
  sidebarOpen: boolean;
  sidebarWidth: number;
  minimapOpen?: boolean;
  activeTabId: string;
  activeWorkspaceId: string;
  openScratchIds: string[];
  expandedGroupIds?: string[];
}

export function scratchFileKey(id: string): string {
  return `${SCRATCH_PREFIX}${id}.txt`;
}

export function createScratchId(): string {
  const stamp = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 7);
  return `s-${stamp}-${rand}`;
}

export function createGroupId(): string {
  const stamp = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 7);
  return `g-${stamp}-${rand}`;
}

export function nextScratchTitle(existingTitles: string[]): string {
  const used = new Set(existingTitles.map((title) => title.trim().toLowerCase()));
  for (let i = 1; i < 1000; i += 1) {
    const candidate = `草稿 ${i}`;
    if (!used.has(candidate.toLowerCase())) return candidate;
  }
  return `草稿 ${Date.now()}`;
}

export function sanitizeScratchTitle(raw: string): string {
  const trimmed = raw.trim().replace(/[\r\n\t]+/g, " ");
  return trimmed.slice(0, 64);
}

export function sanitizeGroupName(raw: string): string {
  const trimmed = raw.trim().replace(/[\r\n\t/\\]+/g, " ");
  return trimmed.slice(0, 48);
}

export function validateGroupName(
  raw: string,
  siblingNames: string[],
  currentName?: string,
): string | null {
  const name = sanitizeGroupName(raw);
  if (!name) return "分组名称不能为空";
  const lower = name.toLowerCase();
  const currentLower = currentName?.trim().toLowerCase();
  if (
    lower !== currentLower &&
    siblingNames.some((sibling) => sibling.trim().toLowerCase() === lower)
  ) {
    return "同级下已存在同名分组";
  }
  return null;
}

export function isGroupDescendant(
  groups: readonly ScratchGroupRecord[],
  candidateParentId: string | null,
  groupId: string,
): boolean {
  if (!candidateParentId) return false;
  if (candidateParentId === groupId) return true;
  const byId = new Map(groups.map((g) => [g.id, g]));
  const visited = new Set<string>();
  let current: string | null = candidateParentId;
  while (current) {
    if (current === groupId) return true;
    if (visited.has(current)) break;
    visited.add(current);
    current = byId.get(current)?.parentId ?? null;
  }
  return false;
}

export function collectDescendantGroupIds(
  groups: readonly ScratchGroupRecord[],
  groupId: string,
): Set<string> {
  const ids = new Set<string>([groupId]);
  let changed = true;
  while (changed) {
    changed = false;
    for (const group of groups) {
      if (group.parentId && ids.has(group.parentId) && !ids.has(group.id)) {
        ids.add(group.id);
        changed = true;
      }
    }
  }
  return ids;
}

export function countGroupContents(
  groups: readonly ScratchGroupRecord[],
  scratchpads: readonly ScratchpadRecord[],
  groupId: string,
): { subgroupCount: number; draftCount: number } {
  const ids = collectDescendantGroupIds(groups, groupId);
  let draftCount = 0;
  for (const pad of scratchpads) {
    if (pad.groupId && ids.has(pad.groupId)) draftCount += 1;
  }
  return {
    subgroupCount: Math.max(0, ids.size - 1),
    draftCount,
  };
}

export function scratchGroupBreadcrumb(
  groups: readonly ScratchGroupRecord[],
  groupId: string | null,
): string[] {
  if (!groupId) return [];
  const byId = new Map(groups.map((g) => [g.id, g]));
  const names: string[] = [];
  const visited = new Set<string>();
  let current: string | null = groupId;
  while (current) {
    if (visited.has(current)) break;
    visited.add(current);
    const group = byId.get(current);
    if (!group) break;
    names.unshift(group.name);
    current = group.parentId;
  }
  return names;
}

export function formatScratchPathLabel(
  groups: readonly ScratchGroupRecord[],
  record: Pick<ScratchpadRecord, "title" | "groupId">,
): string {
  const crumbs = scratchGroupBreadcrumb(groups, record.groupId);
  return ["速记草稿", ...crumbs, record.title].join(" / ");
}

export function buildScratchTree(
  groups: readonly ScratchGroupRecord[],
  scratchpads: readonly ScratchpadRecord[],
  expandedIds: ReadonlySet<string>,
): ScratchTreeNode[] {
  const validGroupIds = new Set(groups.map((g) => g.id));
  const groupsByParent = new Map<string | null, ScratchGroupRecord[]>();
  const draftsByGroup = new Map<string | null, ScratchpadRecord[]>();

  for (const group of groups) {
    const parentId =
      group.parentId &&
      validGroupIds.has(group.parentId) &&
      !isGroupDescendant(groups, group.parentId, group.id)
        ? group.parentId
        : null;
    const list = groupsByParent.get(parentId) ?? [];
    list.push(group);
    groupsByParent.set(parentId, list);
  }

  for (const pad of scratchpads) {
    const groupId = pad.groupId && validGroupIds.has(pad.groupId) ? pad.groupId : null;
    const list = draftsByGroup.get(groupId) ?? [];
    list.push(pad);
    draftsByGroup.set(groupId, list);
  }

  const buildLevel = (parentId: string | null): ScratchTreeNode[] => {
    const childGroups = [...(groupsByParent.get(parentId) ?? [])].sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }),
    );
    const groupNodes: ScratchGroupNode[] = childGroups.map((group) => ({
      kind: "group",
      id: group.id,
      name: group.name,
      parentId,
      expanded: expandedIds.has(group.id),
      children: buildLevel(group.id),
    }));
    const draftNodes: ScratchDraftNode[] = (draftsByGroup.get(parentId) ?? []).map((record) => ({
      kind: "draft",
      id: record.id,
      title: record.title,
      groupId: parentId,
      record,
    }));
    return [...groupNodes, ...draftNodes];
  };

  return buildLevel(null);
}
