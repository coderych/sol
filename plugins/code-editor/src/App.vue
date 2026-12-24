<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import {
  sol,
  SolError,
  type CallOptions,
  type InvocationContext,
  type JsonValue,
  type PathItem,
} from "@sol/sdk";
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  ScrollArea,
} from "@sol/ui";
import {
  PhArrowClockwise,
  PhArrowSquareOut,
  PhCaretDown,
  PhCheck,
  PhCommand,
  PhDotsThree,
  PhFilePlus,
  PhFloppyDisk,
  PhFolder,
  PhFolderOpen,
  PhFolderPlus,
  PhMagnifyingGlass,
  PhMapTrifold,
  PhNotePencil,
  PhSidebarSimple,
  PhSparkle,
  PhWarningCircle,
  PhX,
} from "@phosphor-icons/vue";
import BinaryViewer from "./components/BinaryViewer.vue";
import CodeEditorView, { type CursorSnapshot } from "./components/CodeEditorView.vue";
import CommandPalette, {
  type ContentSearchHit,
  type PaletteCommandItem,
  type PaletteFileItem,
} from "./components/CommandPalette.vue";
import FileTreeItem from "./components/FileTreeItem.vue";
import FileTypeIcon from "./components/FileTypeIcon.vue";
import ScratchTreeItem from "./components/ScratchTreeItem.vue";
import TabBar, { type TabSummary } from "./components/TabBar.vue";
import {
  classifyFileName,
  detectMagicMime,
  formatByteSize,
  isBinaryKind,
  type FileKind,
} from "./lib/files.js";
import {
  AUTO_LANGUAGE_ID,
  LANGUAGE_OPTIONS,
  detectLanguageId,
  getLanguageOption,
  languageLabel,
  resolveEffectiveLanguage,
  tryFormatJson,
  tryMinifyJson,
} from "./lib/languages.js";
import {
  SCRATCH_GROUP_KEY,
  SCRATCH_INDEX_KEY,
  SESSION_STATE_KEY,
  WORKSPACE_LIST_KEY,
  buildScratchTree,
  collectDescendantGroupIds,
  countGroupContents,
  createGroupId,
  createScratchId,
  formatScratchPathLabel,
  isGroupDescendant,
  nextScratchTitle,
  sanitizeGroupName,
  sanitizeScratchTitle,
  scratchFileKey,
  scratchGroupBreadcrumb,
  validateGroupName,
  type PersistedSession,
  type PersistedWorkspace,
  type ScratchGroupNode,
  type ScratchGroupRecord,
  type ScratchTreeNode,
  type ScratchpadRecord,
} from "./lib/scratch.js";
import { searchTextLines } from "./lib/search.js";
import {
  createNodes,
  findTreeNode,
  isVisibleTreeEntry,
  joinDisplayPath,
  joinRelativePath,
  parentDirectory,
  pathSeparator,
  shouldSkipSearchDirectory,
  sortNodes,
  validateNewFileName,
  type DirectoryNode,
  type TreeNode,
} from "./lib/workspace.js";

const AUTO_SAVE_DELAY = 800;
const SCRATCH_PERSIST_DELAY = 360;
const MAX_SEARCH_FILES = 240;
const MAX_SEARCH_FILE_BYTES = 512 * 1024;
const DRAFTS_WORKSPACE_ID = "__drafts__";

const modPrefix =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent)
    ? "⌘"
    : "Ctrl+";

type TabSource =
  | { kind: "scratch"; scratchId: string }
  | { kind: "folder"; workspaceId: string; token: string; relativePath: string }
  | { kind: "file"; token: string; displayPath: string };

type SaveState = "idle" | "saving" | "saved" | "error";

interface OpenTab {
  id: string;
  name: string;
  pathLabel: string;
  source: TabSource;
  fileKind: FileKind;
  /** SVG 文件可在「预览」与「源码」间切换。 */
  svgAsSource: boolean;
  /** `"auto"` 表示按正文自动识别高亮；其余为显式语言 ID。 */
  languageId: string;
  content: string;
  savedContent: string;
  binaryBytes: Uint8Array | null;
  loading: boolean;
  loadError: string;
  saveState: SaveState;
  preview: boolean;
  scrollTop: number;
}

interface WorkspaceFolder {
  id: string;
  name: string;
  displayPath: string;
  token: string;
  writable: boolean;
  loading: boolean;
  error: string;
  nodes: TreeNode[];
}

interface ContextMenuItem {
  label: string;
  danger?: boolean;
  separator?: boolean;
  run?: () => void;
}

// ---------- 当前调用上下文（所有 files.* 调用必须携带 invocationId） ----------
const context = ref<InvocationContext | null>(null);
let initialized = false;

function callOptions(): CallOptions {
  return context.value ? { invocationId: context.value.invocationId } : {};
}

// ---------- 设置 ----------
const settingsValues = ref<Record<string, JsonValue>>({});
const settingsRevision = ref(0);
const autoSave = ref(false);
const fontSize = ref(13);
const tabSize = ref(2);
const wordWrap = ref(true);
const showHiddenFiles = ref(false);

// ---------- 布局与侧栏 ----------
const sidebarOpen = ref(true);
const sidebarWidth = ref(248);
const resizingSidebar = ref(false);
const activeWorkspaceId = ref<string>(DRAFTS_WORKSPACE_ID);
const workspaceMenuOpen = ref(false);

// ---------- 速记草稿与工作区 ----------
const scratchpads = ref<ScratchpadRecord[]>([]);
const scratchGroups = ref<ScratchGroupRecord[]>([]);
const expandedScratchGroups = ref<Set<string>>(new Set());
const selectedScratchGroupId = ref<string | null>(null);
const renamingScratchKind = ref<"" | "group" | "draft">("");
const renamingScratchId = ref("");
const renamingScratchValue = ref("");
const renamingFilePath = ref("");
const renamingFileValue = ref("");
const workspaces = ref<WorkspaceFolder[]>([]);

// ---------- 侧栏指针拖拽移动状态 ----------
const draggingScratch = ref<ScratchTreeNode | null>(null);
const draggingFile = ref<TreeNode | null>(null);
const dragPoint = ref<{ x: number; y: number } | null>(null);
const dropScratchGroupId = ref<string | null>(null);
const dropScratchValid = ref(false);
const dropFolderPath = ref("");
const dropFolderValid = ref(false);

// ---------- 打开的标签与活动状态 ----------
const tabs = ref<OpenTab[]>([]);
const activeTabId = ref("");
const editorRef = ref<InstanceType<typeof CodeEditorView> | null>(null);
const cursor = ref<CursorSnapshot>({
  line: 1,
  column: 1,
  selectionLength: 0,
  selectionCount: 1,
  lineCount: 1,
});

// ---------- 弹窗与面板 ----------
const paletteOpen = ref(false);
const paletteMode = ref<"quick-open" | "commands" | "goto" | "search">("quick-open");
const paletteFiles = ref<PaletteFileItem[]>([]);
const contentHits = ref<ContentSearchHit[]>([]);
const searchingContent = ref(false);

const languagePickerOpen = ref(false);
const languageFilter = ref("");
const languageHighlightIdx = ref(0);
const languageSearchRef = ref<HTMLInputElement | null>(null);
const minimapOpen = ref(true);

const newFileDialogOpen = ref(false);
const newFileWorkspaceId = ref("");
const newFileParentDir = ref("");
const newFileName = ref("");
const newFileError = ref("");

const newFolderDialogOpen = ref(false);
const newFolderWorkspaceId = ref("");
const newFolderParentDir = ref("");
const newFolderName = ref("");
const newFolderError = ref("");

const newGroupDialogOpen = ref(false);
const newGroupParentId = ref<string | null>(null);
const newGroupName = ref("");
const newGroupError = ref("");

const contextMenu = ref<{ x: number; y: number; items: ContextMenuItem[] } | null>(null);

// ---------- 派生状态 ----------
const isDraftsWorkspace = computed(() => activeWorkspaceId.value === DRAFTS_WORKSPACE_ID);
const scratchTree = computed<ScratchTreeNode[]>(() =>
  buildScratchTree(scratchGroups.value, scratchpads.value, expandedScratchGroups.value),
);
const draggingScratchKey = computed(() =>
  draggingScratch.value ? `${draggingScratch.value.kind}:${draggingScratch.value.id}` : "",
);
const dragGhostLabel = computed(() => {
  if (draggingScratch.value) {
    return draggingScratch.value.kind === "group"
      ? draggingScratch.value.name
      : draggingScratch.value.title;
  }
  return draggingFile.value?.name ?? "";
});
const dragGhostIsFolder = computed(() => draggingScratch.value?.kind === "group");
const newGroupParentLabel = computed(() => {
  if (!newGroupParentId.value) return "将在速记草稿根目录创建分组";
  const crumbs = scratchGroupBreadcrumb(scratchGroups.value, newGroupParentId.value);
  return crumbs.length ? `上级分组：${crumbs.join(" / ")}` : "将在速记草稿根目录创建分组";
});
const activeWorkspace = computed(
  () => workspaces.value.find((ws) => ws.id === activeWorkspaceId.value) ?? null,
);
const activeWorkspaceBadge = computed(() => {
  if (isDraftsWorkspace.value) return "草";
  const name = activeWorkspace.value?.name.trim() || "WS";
  const letters = name.replace(/[^A-Za-z0-9\u4e00-\u9fff]/g, "");
  return (letters.slice(0, 2) || name.slice(0, 2)).toUpperCase();
});

const activeTab = computed(() => tabs.value.find((tab) => tab.id === activeTabId.value) ?? null);

const tabLanguageMemo = new WeakMap<
  OpenTab,
  { languageId: string; content: string; result: string }
>();
const tabScrollTops = new Map<string, number>();

function effectiveLanguageOf(tab: OpenTab): string {
  const cached = tabLanguageMemo.get(tab);
  if (cached && cached.languageId === tab.languageId && cached.content === tab.content) {
    return cached.result;
  }
  const result = resolveEffectiveLanguage(tab.languageId, tab.content);
  tabLanguageMemo.set(tab, { languageId: tab.languageId, content: tab.content, result });
  return result;
}

const activeEffectiveLanguageId = computed(() => {
  const tab = activeTab.value;
  if (!tab) return "plain";
  return effectiveLanguageOf(tab);
});

const activeLanguageDisplay = computed(() => {
  const tab = activeTab.value;
  if (!tab) return "Plain Text";
  const eff = effectiveLanguageOf(tab);
  if (tab.languageId === AUTO_LANGUAGE_ID) {
    return eff === "plain" ? "自动 · Plain Text" : `自动 · ${languageLabel(eff)}`;
  }
  return languageLabel(eff);
});

const activeLanguageAccent = computed(
  () => getLanguageOption(activeEffectiveLanguageId.value)?.accentColor ?? "#9ca3af",
);

const isActiveDirty = computed(() => {
  const tab = activeTab.value;
  if (!tab || tab.source.kind === "scratch") return false;
  if (tab.fileKind !== "text" && !(tab.fileKind === "svg" && tab.svgAsSource)) return false;
  return tab.content !== tab.savedContent;
});

const tabSummaries = computed<TabSummary[]>(() =>
  tabs.value.map((tab) => ({
    id: tab.id,
    name: tab.name,
    pathLabel: tab.pathLabel,
    dirty:
      tab.source.kind !== "scratch" &&
      (tab.fileKind === "text" || (tab.fileKind === "svg" && tab.svgAsSource)) &&
      tab.content !== tab.savedContent,
    preview: tab.preview,
    kind: tab.fileKind,
    isScratch: tab.source.kind === "scratch",
    effectiveLanguageId: effectiveLanguageOf(tab),
  })),
);

const activeFolderRelativePath = computed(() => {
  const tab = activeTab.value;
  if (!tab || tab.source.kind !== "folder") return "";
  if (tab.source.workspaceId !== activeWorkspaceId.value) return "";
  return tab.source.relativePath;
});

const showCodeEditor = computed(() => {
  const tab = activeTab.value;
  if (!tab || tab.loading || tab.loadError) return false;
  if (tab.fileKind === "text") return true;
  if (tab.fileKind === "svg" && tab.svgAsSource) return true;
  return false;
});

const languagePickerEntries = computed(() => {
  const q = languageFilter.value.trim().toLowerCase();
  const autoEntry = {
    id: AUTO_LANGUAGE_ID,
    label: "自动检测",
    hint: activeTab.value
      ? languageLabel(resolveEffectiveLanguage(AUTO_LANGUAGE_ID, activeTab.value.content))
      : "Auto",
    accentColor: "#60a5fa",
  };
  const rest = LANGUAGE_OPTIONS.map((opt) => ({
    id: opt.id,
    label: opt.label,
    hint: opt.extensions
      .slice(0, 2)
      .map((e) => `.${e}`)
      .join(" "),
    accentColor: opt.accentColor,
  }));
  const all = [autoEntry, ...rest];
  if (!q) return all;
  return all.filter(
    (item) =>
      item.label.toLowerCase().includes(q) ||
      item.id.toLowerCase().includes(q) ||
      item.hint.toLowerCase().includes(q),
  );
});

// ---------- 定时器与清理 ----------
const scratchTimers = new Map<string, ReturnType<typeof setTimeout>>();
const autoSaveTimers = new Map<string, ReturnType<typeof setTimeout>>();
const unsubscribers: Array<() => void> = [];
let sessionSaveTimer: ReturnType<typeof setTimeout> | null = null;
let contentSearchSeq = 0;

function toast(message: string, tone: "info" | "success" | "warning" | "error" = "info"): void {
  void sol.ui.toast({ message, tone }).catch(() => {});
}

function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof SolError) return error.message;
  if (error instanceof Error && error.message) return error.message;
  return fallback;
}

async function askConfirm(options: {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  tone?: "default" | "destructive";
}): Promise<boolean> {
  try {
    return await sol.ui.confirm({
      cancelLabel: "取消",
      ...options,
    });
  } catch (error) {
    toast(errorMessage(error, "确认对话框未能打开"), "error");
    return false;
  }
}

// ---------- 设置同步 ----------
function applySettings(raw: Record<string, JsonValue> | null | undefined, revision?: number): void {
  if (typeof revision === "number") settingsRevision.value = revision;
  if (!raw) return;
  settingsValues.value = { ...raw };
  if (typeof raw.autoSave === "boolean") autoSave.value = raw.autoSave;
  if (typeof raw.wordWrap === "boolean") wordWrap.value = raw.wordWrap;
  if (typeof raw.showHiddenFiles === "boolean") showHiddenFiles.value = raw.showHiddenFiles;
  const parsedFont = Number(raw.fontSize);
  if (Number.isFinite(parsedFont) && parsedFont >= 11 && parsedFont <= 22) {
    fontSize.value = parsedFont;
  }
  const parsedTab = Number(raw.tabSize);
  if (parsedTab === 2 || parsedTab === 4) {
    tabSize.value = parsedTab;
  }
}

async function toggleAutoSave(): Promise<void> {
  const next = !autoSave.value;
  autoSave.value = next;
  const nextValues = { ...settingsValues.value, autoSave: next };
  try {
    const updated = await sol.settings.set(nextValues, {
      expectedRevision: settingsRevision.value,
    });
    applySettings(updated.values, updated.revision);
  } catch {
    const latest = await sol.settings.get(callOptions()).catch(() => null);
    if (latest) {
      settingsRevision.value = latest.revision;
      settingsValues.value = { ...latest.values, autoSave: next };
      void sol.settings
        .set(settingsValues.value, { expectedRevision: latest.revision })
        .then((snap) => applySettings(snap.values, snap.revision))
        .catch(() => {});
    }
  }
  if (next) {
    flushAllPendingSaves();
  }
  toast(next ? "已开启磁盘文件自动保存" : "已关闭自动保存（手动 ⌘/Ctrl+S 保存）", "info");
}

// ---------- 会话与元数据持久化 ----------
function schedulePersistSession(): void {
  if (sessionSaveTimer) clearTimeout(sessionSaveTimer);
  sessionSaveTimer = setTimeout(() => {
    const payload: PersistedSession = {
      sidebarOpen: sidebarOpen.value,
      sidebarWidth: sidebarWidth.value,
      minimapOpen: minimapOpen.value,
      activeTabId: activeTabId.value,
      activeWorkspaceId: activeWorkspaceId.value,
      openScratchIds: tabs.value
        .filter(
          (tab): tab is OpenTab & { source: { kind: "scratch"; scratchId: string } } =>
            tab.source.kind === "scratch",
        )
        .map((tab) => tab.source.scratchId),
      expandedGroupIds: [...expandedScratchGroups.value],
    };
    void sol.storage
      .set(SESSION_STATE_KEY, payload as unknown as JsonValue, callOptions())
      .catch(() => {});
  }, 250);
}

async function persistScratchIndex(): Promise<void> {
  await sol.storage
    .set(SCRATCH_INDEX_KEY, scratchpads.value as unknown as JsonValue, callOptions())
    .catch(() => {});
}

async function persistScratchGroups(): Promise<void> {
  await sol.storage
    .set(SCRATCH_GROUP_KEY, scratchGroups.value as unknown as JsonValue, callOptions())
    .catch(() => {});
}

async function persistWorkspaces(): Promise<void> {
  const payload: PersistedWorkspace[] = workspaces.value.map((ws) => ({
    displayPath: ws.displayPath,
    name: ws.name,
  }));
  await sol.storage
    .set(WORKSPACE_LIST_KEY, payload as unknown as JsonValue, callOptions())
    .catch(() => {});
}

function syncScratchTabLabels(): void {
  for (const tab of tabs.value) {
    if (tab.source.kind !== "scratch") continue;
    const scratchId = tab.source.scratchId;
    const rec = scratchpads.value.find((s) => s.id === scratchId);
    if (!rec) continue;
    tab.name = rec.title;
    tab.pathLabel = formatScratchPathLabel(scratchGroups.value, rec);
  }
}

// ---------- 速记草稿与分组操作 ----------
async function createScratchpad(
  initialText = "",
  preferredLanguage?: string,
  targetGroupId?: string | null,
): Promise<OpenTab> {
  const id = createScratchId();
  const title = nextScratchTitle(scratchpads.value.map((s) => s.title));
  const languageId = preferredLanguage ?? AUTO_LANGUAGE_ID;
  const resolvedGroupId =
    targetGroupId !== undefined ? targetGroupId : selectedScratchGroupId.value;
  const groupId =
    resolvedGroupId && scratchGroups.value.some((g) => g.id === resolvedGroupId)
      ? resolvedGroupId
      : null;
  const record: ScratchpadRecord = {
    id,
    title,
    languageId,
    detectedLanguageId: resolveEffectiveLanguage(languageId, initialText),
    groupId,
    updatedAt: Date.now(),
  };
  scratchpads.value.unshift(record);
  if (groupId) {
    const nextExpanded = new Set(expandedScratchGroups.value);
    nextExpanded.add(groupId);
    expandedScratchGroups.value = nextExpanded;
  }
  await Promise.all([
    persistScratchIndex(),
    sol.storage.fileWrite(scratchFileKey(id), initialText, callOptions()).catch(() => {}),
  ]);
  const tab = openScratchTab(record, initialText, false);
  schedulePersistSession();
  return tab;
}

function openScratchTab(record: ScratchpadRecord, content: string, preview = false): OpenTab {
  const tabId = `scratch:${record.id}`;
  const existing = tabs.value.find((tab) => tab.id === tabId);
  if (existing) {
    if (!preview) existing.preview = false;
    selectTab(existing.id);
    return existing;
  }
  return insertTab({
    id: tabId,
    name: record.title,
    pathLabel: formatScratchPathLabel(scratchGroups.value, record),
    source: { kind: "scratch", scratchId: record.id },
    fileKind: "text",
    svgAsSource: false,
    languageId: record.languageId || AUTO_LANGUAGE_ID,
    content,
    savedContent: content,
    binaryBytes: null,
    loading: false,
    loadError: "",
    saveState: "saved",
    preview,
    scrollTop: 0,
  });
}

async function openScratchById(scratchId: string, preview = true): Promise<void> {
  const record = scratchpads.value.find((s) => s.id === scratchId);
  if (!record) return;
  const tabId = `scratch:${scratchId}`;
  const existing = tabs.value.find((tab) => tab.id === tabId);
  if (existing) {
    if (!preview) existing.preview = false;
    selectTab(existing.id);
    return;
  }
  const content =
    (await sol.storage.fileRead(scratchFileKey(scratchId), callOptions()).catch(() => "")) ?? "";
  const detected = resolveEffectiveLanguage(record.languageId || AUTO_LANGUAGE_ID, content);
  if (record.detectedLanguageId !== detected) {
    record.detectedLanguageId = detected;
    void persistScratchIndex();
  }
  openScratchTab(record, content, preview);
  schedulePersistSession();
}

function scheduleScratchWrite(tab: OpenTab): void {
  if (tab.source.kind !== "scratch") return;
  const scratchId = tab.source.scratchId;
  const existingTimer = scratchTimers.get(scratchId);
  if (existingTimer) clearTimeout(existingTimer);
  tab.saveState = "saving";
  const contentSnapshot = tab.content;
  const timer = setTimeout(() => {
    scratchTimers.delete(scratchId);
    void sol.storage
      .fileWrite(scratchFileKey(scratchId), contentSnapshot, callOptions())
      .then(() => {
        tab.savedContent = contentSnapshot;
        tab.saveState = "saved";
        const rec = scratchpads.value.find((s) => s.id === scratchId);
        if (rec) {
          rec.detectedLanguageId = resolveEffectiveLanguage(tab.languageId, contentSnapshot);
          rec.updatedAt = Date.now();
          void persistScratchIndex();
        }
      })
      .catch(() => {
        tab.saveState = "error";
      });
  }, SCRATCH_PERSIST_DELAY);
  scratchTimers.set(scratchId, timer);
}

function toggleScratchGroup(groupId: string): void {
  const next = new Set(expandedScratchGroups.value);
  if (next.has(groupId)) next.delete(groupId);
  else next.add(groupId);
  expandedScratchGroups.value = next;
  schedulePersistSession();
}

function openNewGroupDialog(parentId: string | null = selectedScratchGroupId.value): void {
  newGroupParentId.value =
    parentId && scratchGroups.value.some((g) => g.id === parentId) ? parentId : null;
  newGroupName.value = "";
  newGroupError.value = "";
  newGroupDialogOpen.value = true;
  void nextTick(() => {
    document.querySelector<HTMLInputElement>("[data-new-group-input]")?.focus();
  });
}

async function confirmCreateGroup(): Promise<void> {
  const parentId = newGroupParentId.value;
  const siblingNames = scratchGroups.value
    .filter((g) => g.parentId === parentId)
    .map((g) => g.name);
  const err = validateGroupName(newGroupName.value, siblingNames);
  if (err) {
    newGroupError.value = err;
    return;
  }
  const name = sanitizeGroupName(newGroupName.value);
  const record: ScratchGroupRecord = {
    id: createGroupId(),
    name,
    parentId,
    updatedAt: Date.now(),
  };
  scratchGroups.value.push(record);
  const nextExpanded = new Set(expandedScratchGroups.value);
  if (parentId) nextExpanded.add(parentId);
  nextExpanded.add(record.id);
  expandedScratchGroups.value = nextExpanded;
  selectedScratchGroupId.value = record.id;
  newGroupDialogOpen.value = false;
  await persistScratchGroups();
  schedulePersistSession();
  toast(`已创建分组「${name}」`, "success");
}

function startRenameScratch(record: ScratchpadRecord): void {
  renamingScratchKind.value = "draft";
  renamingScratchId.value = record.id;
  renamingScratchValue.value = record.title;
}

function startRenameGroup(node: ScratchGroupNode): void {
  renamingScratchKind.value = "group";
  renamingScratchId.value = node.id;
  renamingScratchValue.value = node.name;
}

function cancelScratchRename(): void {
  renamingScratchKind.value = "";
  renamingScratchId.value = "";
}

function commitScratchRename(node: ScratchTreeNode): void {
  if (renamingScratchKind.value !== node.kind || renamingScratchId.value !== node.id) return;
  const rawValue = renamingScratchValue.value;
  cancelScratchRename();

  if (node.kind === "draft") {
    const next = sanitizeScratchTitle(rawValue);
    if (!next || next === node.record.title) return;
    node.record.title = next;
    node.record.updatedAt = Date.now();
    syncScratchTabLabels();
    void persistScratchIndex();
    return;
  }

  const group = scratchGroups.value.find((g) => g.id === node.id);
  if (!group) return;
  const siblingNames = scratchGroups.value
    .filter((g) => g.parentId === group.parentId && g.id !== group.id)
    .map((g) => g.name);
  const err = validateGroupName(rawValue, siblingNames, group.name);
  if (err) {
    toast(err, "warning");
    return;
  }
  const nextName = sanitizeGroupName(rawValue);
  if (nextName === group.name) return;
  group.name = nextName;
  group.updatedAt = Date.now();
  syncScratchTabLabels();
  void persistScratchGroups();
}

async function deleteScratchpad(record: ScratchpadRecord): Promise<void> {
  const confirmed = await askConfirm({
    title: `删除草稿「${record.title}」？`,
    message: "删除后将无法恢复此草稿内容。",
    confirmLabel: "删除",
    tone: "destructive",
  });
  if (!confirmed) return;
  const timer = scratchTimers.get(record.id);
  if (timer) {
    clearTimeout(timer);
    scratchTimers.delete(record.id);
  }
  scratchpads.value = scratchpads.value.filter((s) => s.id !== record.id);
  await Promise.all([
    persistScratchIndex(),
    sol.storage.fileRemove(scratchFileKey(record.id), callOptions()).catch(() => {}),
  ]);
  const tabId = `scratch:${record.id}`;
  if (tabs.value.some((t) => t.id === tabId)) {
    forceCloseTab(tabId);
  }
  toast(`已删除草稿「${record.title}」`, "success");
  if (!tabs.value.length && !scratchpads.value.length) {
    await createScratchpad("", undefined, null);
  }
}

async function deleteScratchGroup(node: ScratchGroupNode): Promise<void> {
  const { subgroupCount, draftCount } = countGroupContents(
    scratchGroups.value,
    scratchpads.value,
    node.id,
  );
  const parts: string[] = [];
  if (subgroupCount > 0) parts.push(`${subgroupCount} 个子分组`);
  if (draftCount > 0) parts.push(`${draftCount} 篇草稿`);
  const detail = parts.length
    ? `将同时删除其中的 ${parts.join("和")}，删除后无法恢复。`
    : "该分组为空，删除后无法恢复。";
  const confirmed = await askConfirm({
    title: `删除分组「${node.name}」？`,
    message: detail,
    confirmLabel: "删除分组",
    tone: "destructive",
  });
  if (!confirmed) return;

  const groupIds = collectDescendantGroupIds(scratchGroups.value, node.id);
  const removedDrafts = scratchpads.value.filter((pad) => pad.groupId && groupIds.has(pad.groupId));
  for (const pad of removedDrafts) {
    const timer = scratchTimers.get(pad.id);
    if (timer) {
      clearTimeout(timer);
      scratchTimers.delete(pad.id);
    }
    const tabId = `scratch:${pad.id}`;
    if (tabs.value.some((t) => t.id === tabId)) forceCloseTab(tabId);
  }
  scratchpads.value = scratchpads.value.filter((pad) => !pad.groupId || !groupIds.has(pad.groupId));
  scratchGroups.value = scratchGroups.value.filter((g) => !groupIds.has(g.id));
  const nextExpanded = new Set(expandedScratchGroups.value);
  for (const gid of groupIds) nextExpanded.delete(gid);
  expandedScratchGroups.value = nextExpanded;
  if (selectedScratchGroupId.value && groupIds.has(selectedScratchGroupId.value)) {
    selectedScratchGroupId.value = node.parentId;
  }

  await Promise.all([
    persistScratchGroups(),
    persistScratchIndex(),
    ...removedDrafts.map((pad) =>
      sol.storage.fileRemove(scratchFileKey(pad.id), callOptions()).catch(() => {}),
    ),
  ]);
  schedulePersistSession();
  toast(`已删除分组「${node.name}」`, "success");
}

async function moveScratchNode(node: ScratchTreeNode, targetGroupId: string | null): Promise<void> {
  if (node.kind === "draft") {
    if (node.record.groupId === targetGroupId) return;
    node.record.groupId = targetGroupId;
    node.record.updatedAt = Date.now();
    if (targetGroupId) {
      const nextExpanded = new Set(expandedScratchGroups.value);
      nextExpanded.add(targetGroupId);
      expandedScratchGroups.value = nextExpanded;
    }
    syncScratchTabLabels();
    await persistScratchIndex();
    schedulePersistSession();
    return;
  }

  const group = scratchGroups.value.find((g) => g.id === node.id);
  if (!group || group.parentId === targetGroupId) return;
  if (isGroupDescendant(scratchGroups.value, targetGroupId, group.id)) {
    toast("不能将分组移动到自身或子分组中", "warning");
    return;
  }
  const siblingNames = scratchGroups.value
    .filter((g) => g.parentId === targetGroupId && g.id !== group.id)
    .map((g) => g.name);
  const clash = validateGroupName(group.name, siblingNames);
  if (clash) {
    toast(clash, "warning");
    return;
  }
  group.parentId = targetGroupId;
  group.updatedAt = Date.now();
  if (targetGroupId) {
    const nextExpanded = new Set(expandedScratchGroups.value);
    nextExpanded.add(targetGroupId);
    expandedScratchGroups.value = nextExpanded;
  }
  syncScratchTabLabels();
  await persistScratchGroups();
  schedulePersistSession();
}

function scratchEffectiveLanguage(record: ScratchpadRecord): string {
  const openTab = tabs.value.find((t) => t.id === `scratch:${record.id}`);
  if (openTab) return effectiveLanguageOf(openTab);
  if (record.languageId && record.languageId !== AUTO_LANGUAGE_ID) return record.languageId;
  return record.detectedLanguageId || "plain";
}

function scratchLanguageBadge(record: ScratchpadRecord): string | null {
  const eff = scratchEffectiveLanguage(record);
  if (!eff || eff === "plain") return null;
  return getLanguageOption(eff)?.shortLabel ?? eff.toUpperCase();
}

// ---------- 文件系统与工作区操作（所有调用显式传入 callOptions()） ----------
async function openFolderPicker(): Promise<void> {
  workspaceMenuOpen.value = false;
  try {
    const picked = await sol.files.select(
      {
        mode: "directory",
        multiple: false,
        access: "read-write",
      },
      callOptions(),
    );
    const item = picked[0];
    if (!item) return;
    await mountWorkspace(item, true, true);
  } catch (error) {
    toast(errorMessage(error, "打开文件夹失败"), "error");
  }
}

async function mountWorkspace(
  item: PathItem,
  writable: boolean,
  activate = false,
): Promise<WorkspaceFolder> {
  const existing = workspaces.value.find((ws) => ws.id === item.displayPath);
  if (existing) {
    existing.token = item.pathToken;
    existing.writable = writable;
    if (activate) activeWorkspaceId.value = existing.id;
    await refreshWorkspaceRoot(existing);
    return existing;
  }
  const folder: WorkspaceFolder = {
    id: item.displayPath,
    name: item.name || item.displayPath,
    displayPath: item.displayPath,
    token: item.pathToken,
    writable,
    loading: false,
    error: "",
    nodes: [],
  };
  workspaces.value.push(folder);
  if (activate) {
    activeWorkspaceId.value = folder.id;
    sidebarOpen.value = true;
  }
  await persistWorkspaces();
  await refreshWorkspaceRoot(folder);
  return folder;
}

async function refreshWorkspaceRoot(ws: WorkspaceFolder): Promise<void> {
  ws.loading = true;
  ws.error = "";
  try {
    const entries = await sol.files.list(ws.token, "", callOptions());
    ws.nodes = createNodes(entries, "");
  } catch (error) {
    ws.error = errorMessage(error, "无法读取目录");
  } finally {
    ws.loading = false;
  }
}

function collapseAllDirectories(nodes: TreeNode[]): void {
  for (const node of nodes) {
    if (node.kind === "directory") {
      node.expanded = false;
      if (node.children) collapseAllDirectories(node.children);
    }
  }
}

async function toggleDirectoryNode(ws: WorkspaceFolder, node: TreeNode): Promise<void> {
  if (node.kind !== "directory") return;
  if (node.expanded) {
    node.expanded = false;
    return;
  }
  node.expanded = true;
  if (node.children !== null) return;
  await loadDirectoryChildren(ws, node);
}

async function loadDirectoryChildren(ws: WorkspaceFolder, node: DirectoryNode): Promise<void> {
  node.loading = true;
  node.error = "";
  try {
    const entries = await sol.files.list(ws.token, node.path, callOptions());
    node.children = createNodes(entries, node.path);
  } catch (error) {
    node.error = errorMessage(error, "读取目录失败");
  } finally {
    node.loading = false;
  }
}

async function removeWorkspace(ws: WorkspaceFolder): Promise<void> {
  workspaces.value = workspaces.value.filter((item) => item.id !== ws.id);
  if (activeWorkspaceId.value === ws.id) {
    activeWorkspaceId.value = workspaces.value[0]?.id ?? DRAFTS_WORKSPACE_ID;
  }
  await persistWorkspaces();
}

function switchWorkspace(id: string): void {
  activeWorkspaceId.value = id;
  workspaceMenuOpen.value = false;
  schedulePersistSession();
}

async function openFilePicker(): Promise<void> {
  workspaceMenuOpen.value = false;
  try {
    const picked = await sol.files.select(
      {
        mode: "file",
        multiple: true,
        access: "read-write",
      },
      callOptions(),
    );
    for (const item of picked) {
      await openStandaloneFile(item, false);
    }
  } catch (error) {
    toast(errorMessage(error, "打开文件失败"), "error");
  }
}

async function openStandaloneFile(item: PathItem, preview: boolean): Promise<OpenTab> {
  const id = `file:${item.displayPath}`;
  const existing = tabs.value.find((tab) => tab.id === id);
  if (existing) {
    if (!preview) existing.preview = false;
    selectTab(existing.id);
    return existing;
  }
  const detectedLang = detectLanguageId(item.name || item.displayPath);
  const tab = insertTab({
    id,
    name: item.name || item.displayPath,
    pathLabel: item.displayPath,
    source: { kind: "file", token: item.pathToken, displayPath: item.displayPath },
    fileKind: classifyFileName(item.name || item.displayPath),
    svgAsSource: false,
    languageId: detectedLang === "plain" ? AUTO_LANGUAGE_ID : detectedLang,
    content: "",
    savedContent: "",
    binaryBytes: null,
    loading: true,
    loadError: "",
    saveState: "idle",
    preview,
    scrollTop: 0,
  });
  await loadTabPayload(tab);
  return tab;
}

async function openWorkspaceFile(
  ws: WorkspaceFolder,
  relativePath: string,
  name: string,
  preview: boolean,
  gotoLineNumber?: number | null,
): Promise<OpenTab> {
  const id = `ws:${ws.id}:${relativePath}`;
  const existing = tabs.value.find((tab) => tab.id === id);
  if (existing) {
    if (!preview) existing.preview = false;
    selectTab(existing.id);
    if (gotoLineNumber) {
      void nextTick(() => editorRef.value?.gotoLine(gotoLineNumber));
    }
    return existing;
  }
  const sep = pathSeparator(ws.displayPath);
  const pathLabel = joinDisplayPath(ws.displayPath, relativePath, sep);
  const detectedLang = detectLanguageId(name);
  const tab = insertTab({
    id,
    name,
    pathLabel,
    source: { kind: "folder", workspaceId: ws.id, token: ws.token, relativePath },
    fileKind: classifyFileName(name),
    svgAsSource: false,
    languageId: detectedLang === "plain" ? AUTO_LANGUAGE_ID : detectedLang,
    content: "",
    savedContent: "",
    binaryBytes: null,
    loading: true,
    loadError: "",
    saveState: "idle",
    preview,
    scrollTop: 0,
  });
  await loadTabPayload(tab);
  if (gotoLineNumber && tab.fileKind === "text") {
    void nextTick(() => editorRef.value?.gotoLine(gotoLineNumber));
  }
  return tab;
}

function insertTab(rawTab: OpenTab): OpenTab {
  // 必须返回响应式代理对象，确保后续 loadTabPayload 写入 content/loading=false 立即触发视图刷新。
  const tab = reactive(rawTab) as OpenTab;
  if (tab.preview) {
    const previewIdx = tabs.value.findIndex((existing) => existing.preview);
    if (previewIdx >= 0) {
      tabs.value.splice(previewIdx, 1, tab);
      selectTab(tab.id);
      return tab;
    }
  }
  tabs.value.push(tab);
  selectTab(tab.id);
  return tab;
}

async function loadTabPayload(tab: OpenTab): Promise<void> {
  if (tab.source.kind === "scratch") return;
  const token = tab.source.token;
  const relPath = tab.source.kind === "folder" ? tab.source.relativePath : "";
  tab.loading = true;
  tab.loadError = "";

  try {
    if (tab.fileKind === "svg") {
      const bytes = await sol.files.readBinary(token, relPath, callOptions());
      tab.binaryBytes = bytes;
      const decoded = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
      tab.content = decoded;
      tab.savedContent = decoded;
      tab.languageId = "xml";
      tab.saveState = "saved";
      return;
    }

    if (isBinaryKind(tab.fileKind)) {
      const bytes = await sol.files.readBinary(token, relPath, callOptions());
      tab.binaryBytes = bytes;
      tab.saveState = "saved";
      return;
    }

    try {
      const text = await sol.files.readText(token, relPath, callOptions());
      tab.content = text;
      tab.savedContent = text;
      tab.saveState = "saved";
    } catch (error) {
      if (error instanceof SolError && error.code === "UNSUPPORTED_FORMAT") {
        const bytes = await sol.files.readBinary(token, relPath, callOptions());
        tab.binaryBytes = bytes;
        const magicMime = detectMagicMime(bytes);
        if (magicMime?.startsWith("image/")) tab.fileKind = "image";
        else if (magicMime === "application/pdf") tab.fileKind = "pdf";
        else if (magicMime?.startsWith("audio/")) tab.fileKind = "audio";
        else if (magicMime?.startsWith("video/")) tab.fileKind = "video";
        else tab.fileKind = "binary";
        tab.saveState = "saved";
      } else {
        throw error;
      }
    }
  } catch (error) {
    tab.loadError = errorMessage(error, "读取文件失败");
  } finally {
    tab.loading = false;
  }
}

// ---------- 编辑与保存 ----------
function onEditorDirty(): void {
  const tab = activeTab.value;
  if (!tab) return;
  if (tab.preview) tab.preview = false;
  if (tab.source.kind === "scratch") {
    tab.saveState = "saving";
  }
}

function onEditorInput(nextText: string): void {
  const tab = activeTab.value;
  if (!tab) return;
  const wasEmpty = tab.content.length === 0 || !tab.content.slice(0, 64).trim();
  tab.content = nextText;
  if (tab.preview) tab.preview = false;

  if (tab.source.kind === "scratch") {
    // 若旧草稿原本为空且处于 plain，粘贴或写入代码/JSON 时自动切回自动识别模式
    if (wasEmpty && nextText.slice(0, 64).trim() && tab.languageId === "plain") {
      tab.languageId = AUTO_LANGUAGE_ID;
      const scratchId = tab.source.scratchId;
      const rec = scratchpads.value.find((s) => s.id === scratchId);
      if (rec) {
        rec.languageId = AUTO_LANGUAGE_ID;
        void persistScratchIndex();
      }
    }
    scheduleScratchWrite(tab);
    return;
  }

  if (tab.fileKind === "svg") {
    tab.binaryBytes = new TextEncoder().encode(nextText);
  }

  if (autoSave.value) {
    scheduleDiskAutoSave(tab);
  }
}

function scheduleDiskAutoSave(tab: OpenTab): void {
  const prev = autoSaveTimers.get(tab.id);
  if (prev) clearTimeout(prev);
  const timer = setTimeout(() => {
    autoSaveTimers.delete(tab.id);
    if (tab.content !== tab.savedContent) {
      void saveTab(tab, false);
    }
  }, AUTO_SAVE_DELAY);
  autoSaveTimers.set(tab.id, timer);
}

async function saveTab(tab: OpenTab | null = activeTab.value, notify = true): Promise<boolean> {
  if (!tab) return false;
  if (tab.id === activeTabId.value) {
    editorRef.value?.flushContent();
  }
  if (tab.source.kind === "scratch") {
    const scratchId = tab.source.scratchId;
    const pending = scratchTimers.get(scratchId);
    if (pending) {
      clearTimeout(pending);
      scratchTimers.delete(scratchId);
    }
    tab.saveState = "saving";
    const snapshot = tab.content;
    try {
      await sol.storage.fileWrite(scratchFileKey(scratchId), snapshot, callOptions());
      tab.savedContent = snapshot;
      tab.saveState = "saved";
      const rec = scratchpads.value.find((s) => s.id === scratchId);
      if (rec) {
        rec.detectedLanguageId = resolveEffectiveLanguage(tab.languageId, snapshot);
        rec.updatedAt = Date.now();
        void persistScratchIndex();
      }
      if (notify) toast(`已保存草稿「${tab.name}」`, "success");
      return true;
    } catch (error) {
      tab.saveState = "error";
      toast(errorMessage(error, "保存草稿失败"), "error");
      return false;
    }
  }
  if (tab.fileKind !== "text" && !(tab.fileKind === "svg" && tab.svgAsSource)) {
    return false;
  }
  const timer = autoSaveTimers.get(tab.id);
  if (timer) {
    clearTimeout(timer);
    autoSaveTimers.delete(tab.id);
  }
  tab.saveState = "saving";
  const snapshot = tab.content;
  try {
    const token = tab.source.token;
    const relPath = tab.source.kind === "folder" ? tab.source.relativePath : "";
    await sol.files.writeText(token, relPath, snapshot, true, callOptions());
    tab.savedContent = snapshot;
    tab.saveState = "saved";
    if (notify) toast(`已保存 ${tab.name}`, "success");
    return true;
  } catch (error) {
    tab.saveState = "error";
    toast(errorMessage(error, "保存失败"), "error");
    return false;
  }
}

function flushAllPendingSaves(): void {
  editorRef.value?.flushContent();
  for (const tab of tabs.value) {
    if (tab.source.kind === "scratch") {
      if (scratchTimers.has(tab.source.scratchId) || tab.content !== tab.savedContent) {
        void saveTab(tab, false);
      }
    } else if (autoSave.value && tab.content !== tab.savedContent) {
      void saveTab(tab, false);
    }
  }
}

async function saveTabAs(tab: OpenTab | null = activeTab.value): Promise<boolean> {
  if (!tab) return false;
  if (tab.id === activeTabId.value) {
    editorRef.value?.flushContent();
  }
  if (tab.fileKind !== "text" && tab.fileKind !== "svg") return false;
  try {
    const effLang = effectiveLanguageOf(tab);
    const defaultExt = getLanguageOption(effLang)?.extensions[0] ?? "txt";
    const suggestedName = tab.source.kind === "scratch" ? `${tab.name}.${defaultExt}` : tab.name;
    const target = await sol.files.selectSave({ suggestedName }, callOptions());
    if (!target) return false;
    await sol.files.writeText(target.pathToken, "", tab.content, true, callOptions());

    if (tab.source.kind === "scratch") {
      tab.source = { kind: "file", token: target.pathToken, displayPath: target.displayPath };
      tab.id = `file:${target.displayPath}`;
      activeTabId.value = tab.id;
    } else {
      tab.source = { kind: "file", token: target.pathToken, displayPath: target.displayPath };
    }
    tab.name = target.name || target.displayPath;
    tab.pathLabel = target.displayPath;
    const nextLang = detectLanguageId(tab.name);
    tab.languageId = nextLang === "plain" ? AUTO_LANGUAGE_ID : nextLang;
    tab.savedContent = tab.content;
    tab.saveState = "saved";
    tab.preview = false;
    toast(`已保存到 ${tab.name}`, "success");
    return true;
  } catch (error) {
    toast(errorMessage(error, "另存为失败"), "error");
    return false;
  }
}

// ---------- 标签切换、固定、排序与关闭 ----------
function selectTab(id: string): void {
  if (activeTab.value && editorRef.value) {
    editorRef.value.flushContent();
    tabScrollTops.set(activeTab.value.id, editorRef.value.getScrollTop());
  }
  activeTabId.value = id;
  schedulePersistSession();
  void nextTick(() => {
    if (showCodeEditor.value) {
      editorRef.value?.focus();
    }
  });
}

function pinTab(id: string): void {
  const tab = tabs.value.find((t) => t.id === id);
  if (tab) tab.preview = false;
}

function reorderTabs(from: number, to: number): void {
  const list = [...tabs.value];
  const [moved] = list.splice(from, 1);
  if (!moved) return;
  list.splice(to, 0, moved);
  tabs.value = list;
}

function forceCloseTab(id: string): void {
  const idx = tabs.value.findIndex((t) => t.id === id);
  if (idx < 0) return;
  const timer = autoSaveTimers.get(id);
  if (timer) {
    clearTimeout(timer);
    autoSaveTimers.delete(id);
  }
  tabScrollTops.delete(id);
  editorRef.value?.evictTabState(id);
  tabs.value.splice(idx, 1);
  if (activeTabId.value === id) {
    const next = tabs.value[Math.min(idx, tabs.value.length - 1)] ?? null;
    activeTabId.value = next?.id ?? "";
  }
  schedulePersistSession();
}

async function closeTab(id: string): Promise<void> {
  const tab = tabs.value.find((t) => t.id === id);
  if (!tab) return;
  if (tab.id === activeTabId.value) {
    editorRef.value?.flushContent();
  }
  const isDirtyDisk =
    tab.source.kind !== "scratch" &&
    (tab.fileKind === "text" || (tab.fileKind === "svg" && tab.svgAsSource)) &&
    tab.content !== tab.savedContent;

  if (isDirtyDisk) {
    const discard = await askConfirm({
      title: `放弃「${tab.name}」的未保存更改？`,
      message: "关闭此标签页后，尚未写回磁盘的修改将会丢失。",
      confirmLabel: "放弃并关闭",
      tone: "destructive",
    });
    if (!discard) return;
  }
  forceCloseTab(id);
}

// ---------- 新建、重命名与删除文件 ----------
function openNewFileDialog(ws: WorkspaceFolder, dirPath = ""): void {
  newFileWorkspaceId.value = ws.id;
  newFileParentDir.value = dirPath;
  newFileName.value = "";
  newFileError.value = "";
  newFileDialogOpen.value = true;
  void nextTick(() => {
    document.querySelector<HTMLInputElement>("[data-new-file-input]")?.focus();
  });
}

async function confirmCreateFile(): Promise<void> {
  const ws = workspaces.value.find((w) => w.id === newFileWorkspaceId.value);
  if (!ws) return;
  const err = validateNewFileName(newFileName.value);
  if (err) {
    newFileError.value = err;
    return;
  }
  const name = newFileName.value.trim();
  const relPath = joinRelativePath(newFileParentDir.value, name);
  try {
    await sol.files.writeText(ws.token, relPath, "", false, callOptions());
    newFileDialogOpen.value = false;
    if (!newFileParentDir.value) {
      await refreshWorkspaceRoot(ws);
    } else {
      const parentNode = findTreeNode(ws.nodes, newFileParentDir.value);
      if (parentNode && parentNode.kind === "directory") {
        parentNode.expanded = true;
        await loadDirectoryChildren(ws, parentNode);
      }
    }
    await openWorkspaceFile(ws, relPath, name, false);
    toast(`已创建 ${name}`, "success");
  } catch (error) {
    newFileError.value = errorMessage(error, "创建文件失败");
  }
}

function openNewFolderDialog(ws: WorkspaceFolder, dirPath = ""): void {
  newFolderWorkspaceId.value = ws.id;
  newFolderParentDir.value = dirPath;
  newFolderName.value = "";
  newFolderError.value = "";
  newFolderDialogOpen.value = true;
  void nextTick(() => {
    document.querySelector<HTMLInputElement>("[data-new-folder-input]")?.focus();
  });
}

async function confirmCreateFolder(): Promise<void> {
  const ws = workspaces.value.find((w) => w.id === newFolderWorkspaceId.value);
  if (!ws) return;
  const err = validateNewFileName(newFolderName.value);
  if (err) {
    newFolderError.value = err.replace(/文件/g, "文件夹");
    return;
  }
  const name = newFolderName.value.trim();
  const relPath = joinRelativePath(newFolderParentDir.value, name);
  try {
    await sol.files.mkdir(ws.token, relPath, callOptions());
    newFolderDialogOpen.value = false;
    if (!newFolderParentDir.value) {
      await refreshWorkspaceRoot(ws);
    } else {
      const parentNode = findTreeNode(ws.nodes, newFolderParentDir.value);
      if (parentNode && parentNode.kind === "directory") {
        parentNode.expanded = true;
        await loadDirectoryChildren(ws, parentNode);
      }
    }
    const createdNode = findTreeNode(ws.nodes, relPath);
    if (createdNode && createdNode.kind === "directory") {
      createdNode.expanded = true;
      createdNode.children = [];
    }
    toast(`已创建文件夹 ${name}`, "success");
  } catch (error) {
    newFolderError.value = errorMessage(error, "创建文件夹失败");
  }
}

function startRenameWorkspaceFile(node: TreeNode): void {
  if (node.kind !== "file") return;
  renamingFilePath.value = node.path;
  renamingFileValue.value = node.name;
}

async function commitRenameWorkspaceFile(ws: WorkspaceFolder, node: TreeNode): Promise<void> {
  if (renamingFilePath.value !== node.path) return;
  const nextName = renamingFileValue.value.trim();
  renamingFilePath.value = "";
  if (!nextName || nextName === node.name) return;
  const err = validateNewFileName(nextName);
  if (err) {
    toast(err, "warning");
    return;
  }
  const parent = node.path.includes("/") ? node.path.slice(0, node.path.lastIndexOf("/")) : "";
  const nextPath = joinRelativePath(parent, nextName);
  try {
    const text = await sol.files.readText(ws.token, node.path, callOptions());
    await sol.files.writeText(ws.token, nextPath, text, false, callOptions());
    await sol.files.remove(ws.token, node.path, callOptions());
    const oldTabId = `ws:${ws.id}:${node.path}`;
    const existingTab = tabs.value.find((t) => t.id === oldTabId);
    if (existingTab && existingTab.source.kind === "folder") {
      const sep = pathSeparator(ws.displayPath);
      existingTab.id = `ws:${ws.id}:${nextPath}`;
      existingTab.name = nextName;
      existingTab.pathLabel = joinDisplayPath(ws.displayPath, nextPath, sep);
      existingTab.source.relativePath = nextPath;
      const nextLang = detectLanguageId(nextName);
      existingTab.languageId = nextLang === "plain" ? AUTO_LANGUAGE_ID : nextLang;
      if (activeTabId.value === oldTabId) activeTabId.value = existingTab.id;
    }
    await refreshWorkspaceParent(ws, node.path);
    toast(`已重命名为 ${nextName}`, "success");
  } catch (error) {
    toast(errorMessage(error, "重命名失败（二进制文件暂不支持原位重命名）"), "error");
  }
}

async function refreshWorkspaceParent(ws: WorkspaceFolder, relativePath: string): Promise<void> {
  const parent = relativePath.includes("/")
    ? relativePath.slice(0, relativePath.lastIndexOf("/"))
    : "";
  if (!parent) {
    await refreshWorkspaceRoot(ws);
  } else {
    const parentNode = findTreeNode(ws.nodes, parent);
    if (parentNode && parentNode.kind === "directory") {
      await loadDirectoryChildren(ws, parentNode);
    }
  }
}

async function deleteWorkspaceFile(
  ws: WorkspaceFolder,
  node: TreeNode,
  permanent: boolean,
): Promise<void> {
  const isDir = node.kind === "directory";
  const targetKind = isDir ? "文件夹" : "文件";
  const confirmed = await askConfirm({
    title: permanent
      ? `永久删除${targetKind}「${node.name}」？`
      : `将${targetKind}「${node.name}」移入回收站？`,
    message: permanent
      ? `将永久删除 ${node.path}${isDir ? " 及其中的全部内容" : ""}，此操作无法撤销。`
      : `将把 ${node.path}${isDir ? " 及其中的全部内容" : ""} 移入系统回收站，可在回收站中恢复。`,
    confirmLabel: permanent ? "永久删除" : "移入回收站",
    tone: "destructive",
  });
  if (!confirmed) return;
  try {
    if (permanent) {
      await sol.files.remove(ws.token, node.path, callOptions());
    } else {
      await sol.files.trash(ws.token, node.path, callOptions());
    }
    const tabsToClose = tabs.value
      .filter((tab) => {
        if (tab.source.kind !== "folder" || tab.source.workspaceId !== ws.id) return false;
        if (isDir) {
          return (
            tab.source.relativePath === node.path ||
            tab.source.relativePath.startsWith(`${node.path}/`)
          );
        }
        return tab.source.relativePath === node.path;
      })
      .map((tab) => tab.id);
    for (const id of tabsToClose) forceCloseTab(id);
    await refreshWorkspaceParent(ws, node.path);
    toast(
      permanent
        ? `已永久删除${targetKind} ${node.name}`
        : `已将${targetKind} ${node.name} 移入回收站`,
      "success",
    );
  } catch (error) {
    toast(errorMessage(error, permanent ? `删除${targetKind}失败` : "移入回收站失败"), "error");
  }
}

async function deleteOpenedTabFile(tab: OpenTab, permanent: boolean): Promise<void> {
  if (tab.source.kind === "scratch") {
    const scratchId = tab.source.scratchId;
    const rec = scratchpads.value.find((s) => s.id === scratchId);
    if (rec) await deleteScratchpad(rec);
    return;
  }
  const confirmed = await askConfirm({
    title: permanent ? `永久删除「${tab.name}」？` : `将「${tab.name}」移入回收站？`,
    message: permanent
      ? `将永久删除 ${tab.pathLabel}，此操作无法撤销。`
      : `将把 ${tab.pathLabel} 移入系统回收站，可在回收站中恢复。`,
    confirmLabel: permanent ? "永久删除" : "移入回收站",
    tone: "destructive",
  });
  if (!confirmed) return;
  try {
    const token = tab.source.token;
    const relPath = tab.source.kind === "folder" ? tab.source.relativePath : "";
    if (permanent) {
      await sol.files.remove(token, relPath, callOptions());
    } else {
      await sol.files.trash(token, relPath, callOptions());
    }
    const folderWs =
      tab.source.kind === "folder"
        ? workspaces.value.find((w) => w.id === (tab.source as { workspaceId: string }).workspaceId)
        : null;
    forceCloseTab(tab.id);
    if (folderWs && relPath) {
      await refreshWorkspaceParent(folderWs, relPath);
    }
    toast(permanent ? `已永久删除 ${tab.name}` : `已将 ${tab.name} 移入回收站`, "success");
  } catch (error) {
    toast(errorMessage(error, permanent ? "删除文件失败" : "移入回收站失败"), "error");
  }
}

// ---------- 侧栏指针拖拽移动（兼容 Tauri WKWebView / WebView2） ----------
function suppressNextClick(): void {
  const stop = (event: MouseEvent): void => {
    event.stopPropagation();
    event.preventDefault();
    window.removeEventListener("click", stop, true);
  };
  window.addEventListener("click", stop, true);
  window.setTimeout(() => window.removeEventListener("click", stop, true), 300);
}

function hitTestScratchDrop(
  clientX: number,
  clientY: number,
): { targetGroupId: string | null; valid: boolean } | null {
  const dragged = draggingScratch.value;
  if (!dragged) return null;
  const el = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
  if (!el) return null;
  if (el.closest(".sol-drop-root")) {
    const alreadyRoot =
      dragged.kind === "draft" ? dragged.groupId === null : dragged.parentId === null;
    return { targetGroupId: null, valid: !alreadyRoot };
  }
  const row = el.closest<HTMLElement>("[data-scratch-kind][data-scratch-id]");
  if (!row) return null;
  const kind = row.dataset.scratchKind;
  const id = row.dataset.scratchId ?? "";
  let targetGroupId: string | null = null;
  if (kind === "group") {
    targetGroupId = id || null;
  } else if (kind === "draft") {
    targetGroupId = scratchpads.value.find((s) => s.id === id)?.groupId ?? null;
  }
  if (dragged.kind === "draft") {
    return { targetGroupId, valid: dragged.groupId !== targetGroupId };
  }
  const blocked =
    dragged.parentId === targetGroupId ||
    isGroupDescendant(scratchGroups.value, targetGroupId, dragged.id);
  return { targetGroupId, valid: !blocked };
}

function beginScratchDrag(node: ScratchTreeNode, event: PointerEvent): void {
  closeTransientOverlays();
  if (renamingScratchId.value || event.button !== 0 || event.ctrlKey || event.metaKey) return;
  const origin = { x: event.clientX, y: event.clientY };
  let started = false;

  const move = (next: PointerEvent): void => {
    if (!started && Math.hypot(next.clientX - origin.x, next.clientY - origin.y) < 5) return;
    if (!started) {
      started = true;
      draggingScratch.value = node;
      document.body.classList.add("sol-is-dragging");
    }
    dragPoint.value = { x: next.clientX, y: next.clientY };
    const hit = hitTestScratchDrop(next.clientX, next.clientY);
    dropScratchValid.value = hit?.valid ?? false;
    dropScratchGroupId.value = hit?.valid ? hit.targetGroupId : null;
  };

  const finish = (next: PointerEvent): void => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", finish);
    document.body.classList.remove("sol-is-dragging");
    if (!started) return;
    const hit = hitTestScratchDrop(next.clientX, next.clientY);
    draggingScratch.value = null;
    dragPoint.value = null;
    dropScratchValid.value = false;
    dropScratchGroupId.value = null;
    suppressNextClick();
    if (hit?.valid) void moveScratchNode(node, hit.targetGroupId);
  };

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", finish);
}

function hitTestFolderDrop(
  ws: WorkspaceFolder,
  clientX: number,
  clientY: number,
): { targetDir: string; valid: boolean } | null {
  const dragged = draggingFile.value;
  if (!dragged || dragged.kind !== "file") return null;
  const el = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
  if (!el) return null;
  const currentParent = parentDirectory(dragged.path);
  if (el.closest(".sol-drop-root")) {
    return { targetDir: "", valid: currentParent !== "" };
  }
  const row = el.closest<HTMLElement>(".sol-tree-row[data-node-path]");
  if (!row) return null;
  const targetNode = findTreeNode(ws.nodes, row.dataset.nodePath ?? "");
  if (!targetNode) return null;
  const targetDir =
    targetNode.kind === "directory" ? targetNode.path : parentDirectory(targetNode.path);
  return { targetDir, valid: targetDir !== currentParent };
}

function beginFileDrag(ws: WorkspaceFolder, node: TreeNode, event: PointerEvent): void {
  closeTransientOverlays();
  if (
    node.kind !== "file" ||
    renamingFilePath.value ||
    event.button !== 0 ||
    event.ctrlKey ||
    event.metaKey
  ) {
    return;
  }
  const origin = { x: event.clientX, y: event.clientY };
  let started = false;

  const move = (next: PointerEvent): void => {
    if (!started && Math.hypot(next.clientX - origin.x, next.clientY - origin.y) < 5) return;
    if (!started) {
      started = true;
      draggingFile.value = node;
      document.body.classList.add("sol-is-dragging");
    }
    dragPoint.value = { x: next.clientX, y: next.clientY };
    const hit = hitTestFolderDrop(ws, next.clientX, next.clientY);
    dropFolderValid.value = hit?.valid ?? false;
    dropFolderPath.value = hit?.valid ? hit.targetDir : "";
  };

  const finish = (next: PointerEvent): void => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", finish);
    document.body.classList.remove("sol-is-dragging");
    if (!started) return;
    const hit = hitTestFolderDrop(ws, next.clientX, next.clientY);
    draggingFile.value = null;
    dragPoint.value = null;
    dropFolderValid.value = false;
    dropFolderPath.value = "";
    suppressNextClick();
    if (hit?.valid) void moveWorkspaceFile(ws, node, hit.targetDir);
  };

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", finish);
}

async function moveWorkspaceFile(
  ws: WorkspaceFolder,
  node: TreeNode,
  targetDir: string,
): Promise<void> {
  if (node.kind !== "file") return;
  const oldPath = node.path;
  const destination = joinRelativePath(targetDir, node.name);
  if (destination === oldPath) return;
  const clash = findTreeNode(ws.nodes, destination);
  if (clash) {
    toast(`目标目录已存在同名${clash.kind === "file" ? "文件" : "目录"}`, "warning");
    return;
  }
  try {
    const oldTabId = `ws:${ws.id}:${oldPath}`;
    const existingTab = tabs.value.find((t) => t.id === oldTabId);
    const text =
      existingTab && (existingTab.fileKind === "text" || existingTab.fileKind === "svg")
        ? existingTab.content
        : await sol.files.readText(ws.token, oldPath, callOptions());
    await sol.files.writeText(ws.token, destination, text, false, callOptions());
    await sol.files.remove(ws.token, oldPath, callOptions());
    if (existingTab && existingTab.source.kind === "folder") {
      const sep = pathSeparator(ws.displayPath);
      existingTab.id = `ws:${ws.id}:${destination}`;
      existingTab.pathLabel = joinDisplayPath(ws.displayPath, destination, sep);
      existingTab.source.relativePath = destination;
      existingTab.savedContent = text;
      existingTab.saveState = "saved";
      if (activeTabId.value === oldTabId) activeTabId.value = existingTab.id;
    }
    await refreshWorkspaceParent(ws, oldPath);
    if (!targetDir) {
      await refreshWorkspaceRoot(ws);
    } else {
      const targetNode = findTreeNode(ws.nodes, targetDir);
      if (targetNode && targetNode.kind === "directory") {
        targetNode.expanded = true;
        await loadDirectoryChildren(ws, targetNode);
      }
    }
    toast(`已移动 ${node.name}`, "success");
  } catch (error) {
    toast(errorMessage(error, "移动文件失败（二进制文件暂不支持拖动移动）"), "error");
  }
}

// ---------- 系统操作与剪贴板 ----------
async function revealTab(tab: OpenTab | null = activeTab.value): Promise<void> {
  if (!tab || tab.source.kind === "scratch") return;
  try {
    await sol.files.reveal(tab.source.token, callOptions());
  } catch (error) {
    toast(errorMessage(error, "无法在文件管理器中定位"), "error");
  }
}

async function openTabExternal(tab: OpenTab | null = activeTab.value): Promise<void> {
  if (!tab || tab.source.kind === "scratch") return;
  try {
    await sol.files.open(tab.source.token, callOptions());
  } catch (error) {
    toast(errorMessage(error, "无法使用系统默认应用打开"), "error");
  }
}

async function copyToClipboard(text: string, label = "已复制"): Promise<void> {
  try {
    await sol.clipboard.writeText(text);
    toast(label, "success");
  } catch {
    toast("复制失败", "error");
  }
}

// ---------- JSON 格式化 / 压缩 & 语言选择器 ----------
function formatCurrentJson(minify = false): void {
  const tab = activeTab.value;
  if (!tab || !showCodeEditor.value) return;
  editorRef.value?.flushContent();
  const result = minify ? tryMinifyJson(tab.content) : tryFormatJson(tab.content, tabSize.value);
  if (!result.ok) {
    toast(`JSON 解析失败：${result.error}`, "warning");
    return;
  }
  onEditorInput(result.value);
  toast(minify ? "已压缩 JSON" : "已格式化 JSON", "success");
}

function toggleLanguagePicker(): void {
  languagePickerOpen.value = !languagePickerOpen.value;
  if (languagePickerOpen.value) {
    languageFilter.value = "";
    const currentId = activeTab.value?.languageId ?? AUTO_LANGUAGE_ID;
    const idx = languagePickerEntries.value.findIndex((e) => e.id === currentId);
    languageHighlightIdx.value = idx >= 0 ? idx : 0;
    void nextTick(() => languageSearchRef.value?.focus());
  }
}

function setActiveLanguage(languageId: string): void {
  const tab = activeTab.value;
  if (!tab) return;
  tab.languageId = languageId;
  if (tab.source.kind === "scratch") {
    const scratchId = tab.source.scratchId;
    const rec = scratchpads.value.find((s) => s.id === scratchId);
    if (rec) {
      rec.languageId = languageId;
      rec.detectedLanguageId = resolveEffectiveLanguage(languageId, tab.content);
      void persistScratchIndex();
    }
  }
  languagePickerOpen.value = false;
  languageFilter.value = "";
}

function onLanguageKeydown(event: KeyboardEvent): void {
  const list = languagePickerEntries.value;
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    languagePickerOpen.value = false;
    return;
  }
  if (event.key === "ArrowDown") {
    event.preventDefault();
    if (list.length) languageHighlightIdx.value = (languageHighlightIdx.value + 1) % list.length;
    return;
  }
  if (event.key === "ArrowUp") {
    event.preventDefault();
    if (list.length)
      languageHighlightIdx.value = (languageHighlightIdx.value - 1 + list.length) % list.length;
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    const chosen = list[languageHighlightIdx.value];
    if (chosen) setActiveLanguage(chosen.id);
  }
}

watch(languageFilter, () => {
  languageHighlightIdx.value = 0;
});

// ---------- 快速跳转 / 命令面板 / 全文搜索 ----------
async function buildPaletteFileIndex(): Promise<void> {
  const items: PaletteFileItem[] = [];
  for (const s of scratchpads.value) {
    const crumbs = scratchGroupBreadcrumb(scratchGroups.value, s.groupId);
    items.push({
      id: `scratch:${s.id}`,
      name: s.title,
      subtitle: crumbs.length ? `速记草稿 / ${crumbs.join(" / ")}` : "速记草稿",
      kind: "text",
      isScratch: true,
      languageId: scratchEffectiveLanguage(s),
    });
  }
  for (const tab of tabs.value) {
    if (tab.source.kind === "file") {
      items.push({
        id: tab.id,
        name: tab.name,
        subtitle: tab.pathLabel,
        kind: tab.fileKind,
        isScratch: false,
      });
    }
  }
  for (const ws of workspaces.value) {
    const collected = await collectWorkspaceFiles(ws, 300);
    for (const file of collected) {
      items.push({
        id: `ws:${ws.id}:${file.relativePath}`,
        name: file.name,
        subtitle: `${ws.name} / ${file.relativePath}`,
        kind: classifyFileName(file.name),
        isScratch: false,
      });
    }
  }
  paletteFiles.value = items;
}

async function collectWorkspaceFiles(
  ws: WorkspaceFolder,
  limit: number,
): Promise<Array<{ relativePath: string; name: string; size?: number }>> {
  const result: Array<{ relativePath: string; name: string; size?: number }> = [];
  const queue: string[] = [""];
  while (queue.length > 0 && result.length < limit) {
    const dir = queue.shift()!;
    let entries: Array<{ name: string; kind: "file" | "directory"; size?: number }>;
    try {
      entries = await sol.files.list(ws.token, dir, callOptions());
    } catch {
      continue;
    }
    for (const entry of entries) {
      if (!isVisibleTreeEntry(entry, showHiddenFiles.value)) continue;
      const rel = joinRelativePath(dir, entry.name);
      if (entry.kind === "directory") {
        if (!shouldSkipSearchDirectory(entry.name)) queue.push(rel);
      } else {
        result.push({ relativePath: rel, name: entry.name, size: entry.size });
        if (result.length >= limit) break;
      }
    }
  }
  return result;
}

async function openPalette(mode: "quick-open" | "commands" | "goto" | "search"): Promise<void> {
  workspaceMenuOpen.value = false;
  languagePickerOpen.value = false;
  paletteMode.value = mode;
  paletteOpen.value = true;
  contentHits.value = [];
  if (mode === "quick-open") {
    await buildPaletteFileIndex();
  }
}

async function runWorkspaceContentSearch(query: string): Promise<void> {
  const seq = ++contentSearchSeq;
  const trimmed = query.trim();
  if (!trimmed) {
    contentHits.value = [];
    searchingContent.value = false;
    return;
  }
  searchingContent.value = true;
  const hits: ContentSearchHit[] = [];

  try {
    for (const s of scratchpads.value) {
      if (seq !== contentSearchSeq) return;
      const openTab = tabs.value.find((t) => t.id === `scratch:${s.id}`);
      const text = openTab
        ? openTab.content
        : ((await sol.storage.fileRead(scratchFileKey(s.id), callOptions()).catch(() => "")) ?? "");
      const crumbs = scratchGroupBreadcrumb(scratchGroups.value, s.groupId);
      const subtitle = crumbs.length ? `速记草稿 / ${crumbs.join(" / ")}` : "速记草稿";
      const matches = searchTextLines(text, trimmed, 10);
      for (const match of matches) {
        hits.push({
          id: `scratch:${s.id}:${match.line}`,
          fileId: `scratch:${s.id}`,
          fileName: s.title,
          subtitle,
          match,
        });
      }
    }

    for (const tab of tabs.value) {
      if (tab.source.kind !== "file" || tab.fileKind !== "text") continue;
      const matches = searchTextLines(tab.content, trimmed, 10);
      for (const match of matches) {
        hits.push({
          id: `${tab.id}:${match.line}`,
          fileId: tab.id,
          fileName: tab.name,
          subtitle: tab.pathLabel,
          match,
        });
      }
    }

    let scanned = 0;
    for (const ws of workspaces.value) {
      const files = await collectWorkspaceFiles(ws, MAX_SEARCH_FILES);
      for (const file of files) {
        if (seq !== contentSearchSeq) return;
        if (scanned >= MAX_SEARCH_FILES || hits.length >= 120) break;
        const kind = classifyFileName(file.name);
        if (kind !== "text" && kind !== "svg") continue;
        if (file.size !== undefined && file.size > MAX_SEARCH_FILE_BYTES) continue;
        scanned += 1;
        const tabId = `ws:${ws.id}:${file.relativePath}`;
        const existingTab = tabs.value.find((t) => t.id === tabId);
        let text: string;
        if (existingTab) {
          text = existingTab.content;
        } else {
          try {
            text = await sol.files.readText(ws.token, file.relativePath, callOptions());
          } catch {
            continue;
          }
        }
        const matches = searchTextLines(text, trimmed, 8);
        for (const match of matches) {
          hits.push({
            id: `${tabId}:${match.line}`,
            fileId: tabId,
            fileName: file.name,
            subtitle: `${ws.name} / ${file.relativePath}`,
            match,
          });
        }
      }
    }
    if (seq === contentSearchSeq) {
      contentHits.value = hits.slice(0, 120);
    }
  } finally {
    if (seq === contentSearchSeq) {
      searchingContent.value = false;
    }
  }
}

async function handlePaletteOpenFile(fileId: string, line: number | null): Promise<void> {
  if (fileId.startsWith("scratch:")) {
    const id = fileId.slice("scratch:".length);
    await openScratchById(id, false);
    if (line) void nextTick(() => editorRef.value?.gotoLine(line));
    return;
  }
  const existing = tabs.value.find((t) => t.id === fileId);
  if (existing) {
    selectTab(existing.id);
    if (line) void nextTick(() => editorRef.value?.gotoLine(line));
    return;
  }
  if (fileId.startsWith("ws:")) {
    const rest = fileId.slice(3);
    for (const ws of workspaces.value) {
      const prefix = `${ws.id}:`;
      if (rest.startsWith(prefix)) {
        const rel = rest.slice(prefix.length);
        const name = rel.split("/").pop() ?? rel;
        await openWorkspaceFile(ws, rel, name, false, line);
        return;
      }
    }
  }
}

const paletteCommands = computed<PaletteCommandItem[]>(() => [
  {
    id: "new-scratch",
    label: "新建速记草稿",
    shortcut: `${modPrefix}N`,
    run: () => void createScratchpad(""),
  },
  {
    id: "open-file",
    label: "打开本地文件（代码 / 图片 / PDF / 二进制）",
    shortcut: `${modPrefix}O`,
    run: () => void openFilePicker(),
  },
  {
    id: "toggle-minimap",
    label: minimapOpen.value ? "隐藏代码缩略图（Minimap）" : "显示代码缩略图（Minimap）",
    shortcut: `${modPrefix}⇧M`,
    run: () => {
      minimapOpen.value = !minimapOpen.value;
      schedulePersistSession();
    },
  },
  {
    id: "open-folder",
    label: "打开工作区文件夹",
    run: () => void openFolderPicker(),
  },
  {
    id: "save-file",
    label: "保存当前文件",
    shortcut: `${modPrefix}S`,
    run: () => void saveTab(),
  },
  {
    id: "save-as",
    label: "另存为…",
    shortcut: `${modPrefix}⇧S`,
    run: () => void saveTabAs(),
  },
  {
    id: "find",
    label: "文件内查找",
    shortcut: `${modPrefix}F`,
    run: () => editorRef.value?.openFind(false),
  },
  {
    id: "replace",
    label: "文件内查找并替换",
    shortcut: `${modPrefix}H`,
    run: () => editorRef.value?.openFind(true),
  },
  {
    id: "global-search",
    label: "在工作区与草稿中全局搜索",
    shortcut: `${modPrefix}K`,
    run: () => void openPalette("search"),
  },
  {
    id: "goto-line",
    label: "跳转到指定行",
    shortcut: `${modPrefix}G`,
    run: () => void openPalette("goto"),
  },
  {
    id: "format-json",
    label: "格式化 JSON",
    hint: "Pretty Print",
    run: () => formatCurrentJson(false),
  },
  {
    id: "minify-json",
    label: "压缩 JSON",
    hint: "Minify",
    run: () => formatCurrentJson(true),
  },
  {
    id: "toggle-sidebar",
    label: sidebarOpen.value ? "隐藏侧边栏" : "显示侧边栏",
    shortcut: `${modPrefix}B`,
    run: () => {
      sidebarOpen.value = !sidebarOpen.value;
      schedulePersistSession();
    },
  },
  {
    id: "toggle-auto-save",
    label: autoSave.value ? "关闭磁盘文件自动保存" : "开启磁盘文件自动保存",
    run: () => void toggleAutoSave(),
  },
  {
    id: "toggle-wrap",
    label: wordWrap.value ? "关闭自动换行" : "开启自动换行",
    shortcut: "Alt+Z",
    run: () => {
      wordWrap.value = !wordWrap.value;
    },
  },
  {
    id: "toggle-hidden",
    label: showHiddenFiles.value ? "隐藏点开头文件" : "显示隐藏文件（.env / .gitignore）",
    run: () => {
      showHiddenFiles.value = !showHiddenFiles.value;
    },
  },
  {
    id: "toggle-tab-size",
    label: `切换缩进宽度（当前 ${tabSize.value} 空格）`,
    run: () => {
      tabSize.value = tabSize.value === 2 ? 4 : 2;
    },
  },
]);

// ---------- 右键菜单 ----------
function openContextMenu(event: MouseEvent, items: ContextMenuItem[]): void {
  const menuWidth = 190;
  const menuHeight = items.length * 30 + 12;
  const x = Math.min(event.clientX, window.innerWidth - menuWidth - 8);
  const y = Math.min(event.clientY, window.innerHeight - menuHeight - 8);
  contextMenu.value = { x: Math.max(8, x), y: Math.max(8, y), items };
}

function openTabContextMenu(tabId: string, event: MouseEvent): void {
  const tab = tabs.value.find((t) => t.id === tabId);
  if (!tab) return;
  const items: ContextMenuItem[] = [
    { label: "关闭", run: () => void closeTab(tab.id) },
    {
      label: "关闭其他标签",
      run: () => {
        const ids = tabs.value.filter((other) => other.id !== tab.id).map((other) => other.id);
        for (const id of ids) void closeTab(id);
      },
    },
    {
      label: "关闭全部标签",
      run: () => {
        const ids = tabs.value.map((t) => t.id);
        for (const id of ids) void closeTab(id);
      },
    },
    { label: "", separator: true },
    {
      label: "复制路径",
      run: () => void copyToClipboard(tab.pathLabel, "已复制路径"),
    },
  ];
  if (tab.fileKind === "text" || tab.fileKind === "svg") {
    items.push({ label: "另存为…", run: () => void saveTabAs(tab) });
  }
  if (tab.source.kind !== "scratch") {
    items.push({ label: "在文件管理器中显示", run: () => void revealTab(tab) });
    items.push({ label: "系统默认应用打开", run: () => void openTabExternal(tab) });
    items.push({ label: "", separator: true });
    items.push({
      label: "移入回收站",
      danger: true,
      run: () => void deleteOpenedTabFile(tab, false),
    });
    items.push({
      label: "永久删除文件",
      danger: true,
      run: () => void deleteOpenedTabFile(tab, true),
    });
  }
  openContextMenu(event, items);
}

function openTreeContextMenu(ws: WorkspaceFolder, node: TreeNode, event: MouseEvent): void {
  const sep = pathSeparator(ws.displayPath);
  const fullPath = joinDisplayPath(ws.displayPath, node.path, sep);
  const items: ContextMenuItem[] = [];
  if (node.kind === "directory") {
    items.push({ label: "在此目录新建文件", run: () => openNewFileDialog(ws, node.path) });
    items.push({ label: "在此目录新建文件夹", run: () => openNewFolderDialog(ws, node.path) });
    items.push({
      label: "刷新目录",
      run: () => void loadDirectoryChildren(ws, node),
    });
    items.push({
      label: "复制完整路径",
      run: () => void copyToClipboard(fullPath, "已复制路径"),
    });
    items.push({
      label: "复制相对路径",
      run: () => void copyToClipboard(node.path, "已复制相对路径"),
    });
    items.push({ label: "", separator: true });
    items.push({
      label: "移入回收站",
      danger: true,
      run: () => void deleteWorkspaceFile(ws, node, false),
    });
    items.push({
      label: "永久删除文件夹",
      danger: true,
      run: () => void deleteWorkspaceFile(ws, node, true),
    });
  } else {
    items.push({
      label: "固定标签打开",
      run: () => void openWorkspaceFile(ws, node.path, node.name, false),
    });
    if (classifyFileName(node.name) === "text") {
      items.push({
        label: "重命名",
        run: () => startRenameWorkspaceFile(node),
      });
    }
    items.push({
      label: "复制完整路径",
      run: () => void copyToClipboard(fullPath, "已复制路径"),
    });
    items.push({
      label: "复制相对路径",
      run: () => void copyToClipboard(node.path, "已复制相对路径"),
    });
    items.push({ label: "", separator: true });
    items.push({
      label: "移入回收站",
      danger: true,
      run: () => void deleteWorkspaceFile(ws, node, false),
    });
    items.push({
      label: "永久删除",
      danger: true,
      run: () => void deleteWorkspaceFile(ws, node, true),
    });
  }
  openContextMenu(event, items);
}

function openScratchGroupContextMenu(node: ScratchGroupNode, event: MouseEvent): void {
  const items: ContextMenuItem[] = [
    { label: "在此新建草稿", run: () => void createScratchpad("", undefined, node.id) },
    { label: "在此新建子分组", run: () => openNewGroupDialog(node.id) },
    { label: "重命名", run: () => startRenameGroup(node) },
  ];
  if (node.parentId !== null) {
    items.push({ label: "移到根目录", run: () => void moveScratchNode(node, null) });
  }
  items.push({ label: "", separator: true });
  items.push({ label: "删除分组", danger: true, run: () => void deleteScratchGroup(node) });
  openContextMenu(event, items);
}

function openScratchContextMenu(record: ScratchpadRecord, event: MouseEvent): void {
  const items: ContextMenuItem[] = [
    { label: "固定标签打开", run: () => void openScratchById(record.id, false) },
    { label: "重命名", run: () => startRenameScratch(record) },
  ];
  if (record.groupId !== null) {
    items.push({
      label: "移到根目录",
      run: () =>
        void moveScratchNode(
          {
            kind: "draft",
            id: record.id,
            title: record.title,
            groupId: record.groupId,
            record,
          },
          null,
        ),
    });
  }
  items.push({ label: "", separator: true });
  items.push({ label: "删除草稿", danger: true, run: () => void deleteScratchpad(record) });
  openContextMenu(event, items);
}

function openSidebarMoreMenu(event: MouseEvent): void {
  const ws = activeWorkspace.value;
  const items: ContextMenuItem[] = [];
  if (isDraftsWorkspace.value) {
    items.push({ label: "新建草稿", run: () => void createScratchpad("") });
    items.push({ label: "新建分组", run: () => openNewGroupDialog(null) });
    items.push({ label: "", separator: true });
  } else if (ws) {
    items.push({ label: "新建文件", run: () => openNewFileDialog(ws, "") });
    items.push({ label: "新建文件夹", run: () => openNewFolderDialog(ws, "") });
    items.push({ label: "刷新目录", run: () => void refreshWorkspaceRoot(ws) });
    items.push({ label: "全部折叠目录", run: () => collapseAllDirectories(ws.nodes) });
    items.push({
      label: showHiddenFiles.value ? "隐藏点开头文件" : "显示隐藏文件（.env / .gitignore）",
      run: () => {
        showHiddenFiles.value = !showHiddenFiles.value;
      },
    });
    items.push({ label: "", separator: true });
  }
  items.push({ label: "打开本地文件…", run: () => void openFilePicker() });
  items.push({ label: "打开文件夹…", run: () => void openFolderPicker() });
  items.push({ label: "", separator: true });
  items.push({
    label: autoSave.value ? "关闭自动保存" : "开启自动保存",
    run: () => void toggleAutoSave(),
  });
  openContextMenu(event, items);
}

function openEditorContextMenu(event: MouseEvent): void {
  const tab = activeTab.value;
  if (!tab) return;
  const selected = editorRef.value?.getSelectedText() ?? "";
  const items: ContextMenuItem[] = [];
  if (selected) {
    items.push({
      label: "复制选中内容",
      run: () => void copyToClipboard(selected, "已复制"),
    });
  }
  items.push({
    label: "全选",
    run: () => editorRef.value?.selectAllText(),
  });
  items.push({ label: "", separator: true });
  items.push({
    label: "文件内查找",
    run: () => editorRef.value?.openFind(false),
  });
  items.push({
    label: "查找并替换",
    run: () => editorRef.value?.openFind(true),
  });
  items.push({
    label: minimapOpen.value ? "隐藏代码缩略图" : "显示代码缩略图",
    run: () => {
      minimapOpen.value = !minimapOpen.value;
      schedulePersistSession();
    },
  });
  if (activeEffectiveLanguageId.value === "json") {
    items.push({ label: "", separator: true });
    items.push({ label: "格式化 JSON", run: () => formatCurrentJson(false) });
    items.push({ label: "压缩 JSON", run: () => formatCurrentJson(true) });
  }
  items.push({ label: "", separator: true });
  items.push({
    label: "复制路径",
    run: () => void copyToClipboard(tab.pathLabel, "已复制路径"),
  });
  openContextMenu(event, items);
}

// ---------- 侧栏拖拽调宽 ----------
function startSidebarResize(event: PointerEvent): void {
  resizingSidebar.value = true;
  const startX = event.clientX;
  const startWidth = sidebarWidth.value;
  const onMove = (moveEvent: PointerEvent) => {
    const next = Math.max(180, Math.min(440, startWidth + (moveEvent.clientX - startX)));
    sidebarWidth.value = next;
  };
  const onUp = () => {
    resizingSidebar.value = false;
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    schedulePersistSession();
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
}

// ---------- 全局鼠标右键防护（阻止 macOS WebKit 任意区域右键自动选词） ----------
function handleGlobalMousedown(event: MouseEvent): void {
  const isSecondary =
    event.button === 2 || (modPrefix === "⌘" && event.button === 0 && event.ctrlKey);
  if (!isSecondary) return;
  const target = event.target as HTMLElement | null;
  if (target?.closest("input, textarea")) return;
  event.preventDefault();
}

// ---------- 全局键盘快捷键（捕获阶段统一处理，防止重复触发与浏览器默认行为） ----------
function handleGlobalKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented) return;
  const mod = event.metaKey || event.ctrlKey;
  const key = event.key.toLowerCase();

  if (mod && !event.altKey) {
    if (key === "s" && event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void saveTabAs();
      return;
    }
    if (key === "s" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void saveTab();
      return;
    }
    if (key === "k" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      if (paletteOpen.value && paletteMode.value === "search") paletteOpen.value = false;
      else void openPalette("search");
      return;
    }
    if (key === "f" && event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      if (paletteOpen.value && paletteMode.value === "search") paletteOpen.value = false;
      else void openPalette("search");
      return;
    }
    if (key === "f" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      if (showCodeEditor.value) editorRef.value?.openFind(false);
      else void openPalette("search");
      return;
    }
    if (key === "h" && !event.shiftKey && showCodeEditor.value) {
      event.preventDefault();
      event.stopPropagation();
      editorRef.value?.openFind(true);
      return;
    }
    if (key === "n" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void createScratchpad("");
      return;
    }
    if (key === "m" && event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      if (showCodeEditor.value) {
        minimapOpen.value = !minimapOpen.value;
        schedulePersistSession();
      }
      return;
    }
    if (key === "o" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void openFilePicker();
      return;
    }
    if (key === "w" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      if (activeTabId.value) void closeTab(activeTabId.value);
      return;
    }
    if (key === "b" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      sidebarOpen.value = !sidebarOpen.value;
      schedulePersistSession();
      return;
    }
    if (key === "p" && event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void openPalette("commands");
      return;
    }
    if (key === "p" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void openPalette("quick-open");
      return;
    }
    if (key === "g" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void openPalette("goto");
      return;
    }
  }

  if (event.key === "F2" && !mod && !event.altKey && !event.shiftKey) {
    const tab = activeTab.value;
    if (tab?.source.kind === "scratch") {
      const scratchId = tab.source.scratchId;
      const rec = scratchpads.value.find((s) => s.id === scratchId);
      if (rec) {
        event.preventDefault();
        startRenameScratch(rec);
      }
    }
    return;
  }

  if (event.altKey && !mod && !event.shiftKey && key === "z") {
    event.preventDefault();
    wordWrap.value = !wordWrap.value;
  }
}

// ---------- 初始化与进入上下文 ----------
async function hydrateState(): Promise<void> {
  const [savedSettings, savedGroups, savedScratches, savedWorkspaces, savedSession] =
    await Promise.all([
      sol.settings.get(callOptions()).catch(() => null),
      sol.storage.get<JsonValue>(SCRATCH_GROUP_KEY, callOptions()).catch(() => null),
      sol.storage.get<JsonValue>(SCRATCH_INDEX_KEY, callOptions()).catch(() => null),
      sol.storage.get<JsonValue>(WORKSPACE_LIST_KEY, callOptions()).catch(() => null),
      sol.storage.get<JsonValue>(SESSION_STATE_KEY, callOptions()).catch(() => null),
    ]);

  applySettings(savedSettings?.values, savedSettings?.revision);

  if (Array.isArray(savedGroups)) {
    scratchGroups.value = savedGroups
      .filter(
        (item): item is Record<string, JsonValue> =>
          Boolean(item) && typeof item === "object" && !Array.isArray(item),
      )
      .map((item) => ({
        id: String(item.id ?? ""),
        name: sanitizeGroupName(String(item.name ?? "未命名分组")) || "未命名分组",
        parentId: typeof item.parentId === "string" && item.parentId ? item.parentId : null,
        updatedAt: Number(item.updatedAt ?? Date.now()),
      }))
      .filter((item) => Boolean(item.id));
  }

  if (Array.isArray(savedScratches)) {
    scratchpads.value = savedScratches
      .filter(
        (item): item is Record<string, JsonValue> =>
          Boolean(item) && typeof item === "object" && !Array.isArray(item),
      )
      .map((item) => {
        const rawLang = typeof item.languageId === "string" ? item.languageId : "";
        return {
          id: String(item.id ?? ""),
          title: String(item.title ?? "草稿"),
          languageId: !rawLang || rawLang === "plain" ? AUTO_LANGUAGE_ID : rawLang,
          detectedLanguageId:
            typeof item.detectedLanguageId === "string" && item.detectedLanguageId
              ? item.detectedLanguageId
              : undefined,
          groupId: typeof item.groupId === "string" && item.groupId ? item.groupId : null,
          updatedAt: Number(item.updatedAt ?? Date.now()),
        };
      })
      .filter((item) => Boolean(item.id));
  }

  const session =
    savedSession && typeof savedSession === "object" && !Array.isArray(savedSession)
      ? (savedSession as Partial<PersistedSession>)
      : null;

  if (session) {
    if (typeof session.sidebarOpen === "boolean") sidebarOpen.value = session.sidebarOpen;
    if (typeof session.minimapOpen === "boolean") minimapOpen.value = session.minimapOpen;
    if (typeof session.sidebarWidth === "number") {
      sidebarWidth.value = Math.max(180, Math.min(440, session.sidebarWidth));
    }
    if (Array.isArray(session.expandedGroupIds)) {
      expandedScratchGroups.value = new Set(
        session.expandedGroupIds.filter((id): id is string => typeof id === "string"),
      );
    } else if (scratchGroups.value.length) {
      expandedScratchGroups.value = new Set(
        scratchGroups.value.filter((g) => g.parentId === null).map((g) => g.id),
      );
    }
  } else if (scratchGroups.value.length) {
    expandedScratchGroups.value = new Set(
      scratchGroups.value.filter((g) => g.parentId === null).map((g) => g.id),
    );
  }

  // 恢复上次授权的工作区文件夹（携带当前 invocationId）
  if (Array.isArray(savedWorkspaces)) {
    for (const raw of savedWorkspaces) {
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) continue;
      const displayPath = String((raw as Record<string, unknown>).displayPath ?? "");
      if (!displayPath) continue;
      try {
        const restored = await sol.files.restore({ displayPath, write: true }, callOptions());
        await mountWorkspace(restored, true, false);
      } catch {
        try {
          const readOnly = await sol.files.restore({ displayPath, write: false }, callOptions());
          await mountWorkspace(readOnly, false, false);
        } catch {
          // 授权记忆失效或目录已移动，静默跳过
        }
      }
    }
  }

  if (
    session?.activeWorkspaceId &&
    (session.activeWorkspaceId === DRAFTS_WORKSPACE_ID ||
      workspaces.value.some((ws) => ws.id === session.activeWorkspaceId))
  ) {
    activeWorkspaceId.value = session.activeWorkspaceId;
  }

  const openIds = Array.isArray(session?.openScratchIds) ? session.openScratchIds : [];
  for (const id of openIds) {
    if (scratchpads.value.some((s) => s.id === id)) {
      await openScratchById(id, false);
    }
  }

  // 后台为尚未缓存识别语言的草稿补齐自动检测结果，便于侧栏立即展示对应文件类型图标
  void (async () => {
    let changed = false;
    for (const pad of scratchpads.value) {
      if (pad.detectedLanguageId) continue;
      const content =
        (await sol.storage.fileRead(scratchFileKey(pad.id), callOptions()).catch(() => "")) ?? "";
      const detected = resolveEffectiveLanguage(pad.languageId || AUTO_LANGUAGE_ID, content);
      if (pad.detectedLanguageId !== detected) {
        pad.detectedLanguageId = detected;
        changed = true;
      }
    }
    if (changed) void persistScratchIndex();
  })();

  if (!tabs.value.length) {
    if (scratchpads.value.length > 0) {
      await openScratchById(scratchpads.value[0]!.id, false);
    } else {
      await createScratchpad("");
    }
  } else if (session?.activeTabId && tabs.value.some((t) => t.id === session.activeTabId)) {
    selectTab(session.activeTabId);
  }
}

async function handleEnterContext(next: InvocationContext): Promise<void> {
  context.value = next;

  if (!initialized) {
    initialized = true;
    await hydrateState();
  }

  const args = next.args as { folder?: string; file?: string } | undefined;
  if (args?.folder) {
    try {
      const restored = await sol.files.restore(
        { displayPath: args.folder, write: true },
        callOptions(),
      );
      await mountWorkspace(restored, true, true);
    } catch {
      // 未授权路径无法静默打开
    }
  }
  if (args?.file) {
    try {
      const restored = await sol.files.restore(
        { displayPath: args.file, write: true },
        callOptions(),
      );
      await openStandaloneFile(restored, false);
    } catch {
      // 忽略未授权路径
    }
  }
  if (next.input?.kind === "text" && next.input.text.trim()) {
    await createScratchpad(next.input.text, AUTO_LANGUAGE_ID);
  }
}

function closeTransientOverlays(): void {
  contextMenu.value = null;
  languagePickerOpen.value = false;
  workspaceMenuOpen.value = false;
}

function handleGlobalPointerdown(event: PointerEvent): void {
  const target = event.target as HTMLElement | null;
  if (contextMenu.value && !target?.closest(".sol-ctx-menu")) {
    contextMenu.value = null;
  }
  if (workspaceMenuOpen.value && !target?.closest(".sol-workspace-menu, .sol-workspace-trigger")) {
    workspaceMenuOpen.value = false;
  }
  if (languagePickerOpen.value && !target?.closest(".sol-lang-popover, [data-lang-trigger]")) {
    languagePickerOpen.value = false;
  }
}

onMounted(async () => {
  window.addEventListener("pointerdown", handleGlobalPointerdown, true);
  window.addEventListener("mousedown", handleGlobalMousedown, true);
  window.addEventListener("keydown", handleGlobalKeydown, true);
  window.addEventListener("click", closeTransientOverlays);

  unsubscribers.push(
    sol.settings.onChange((snapshot) => applySettings(snapshot.values, snapshot.revision)),
    sol.lifecycle.onHide(() => flushAllPendingSaves()),
    sol.ui.onDefaultAction((event) => {
      if (event.action !== "escape") return;
      if (paletteOpen.value) {
        event.preventDefault();
        paletteOpen.value = false;
      } else if (languagePickerOpen.value) {
        event.preventDefault();
        languagePickerOpen.value = false;
      } else if (workspaceMenuOpen.value) {
        event.preventDefault();
        workspaceMenuOpen.value = false;
      } else if (contextMenu.value) {
        event.preventDefault();
        contextMenu.value = null;
      } else if (newFileDialogOpen.value) {
        event.preventDefault();
        newFileDialogOpen.value = false;
      } else if (newFolderDialogOpen.value) {
        event.preventDefault();
        newFolderDialogOpen.value = false;
      } else if (newGroupDialogOpen.value) {
        event.preventDefault();
        newGroupDialogOpen.value = false;
      } else if (renamingScratchId.value) {
        event.preventDefault();
        cancelScratchRename();
      } else if (renamingFilePath.value) {
        event.preventDefault();
        renamingFilePath.value = "";
      } else if (editorRef.value?.dismissFind()) {
        event.preventDefault();
      }
    }),
    sol.lifecycle.onEnter((next) => {
      void handleEnterContext(next);
    }),
  );

  await sol.commands.ready();
});

onBeforeUnmount(() => {
  flushAllPendingSaves();
  window.removeEventListener("pointerdown", handleGlobalPointerdown, true);
  window.removeEventListener("mousedown", handleGlobalMousedown, true);
  window.removeEventListener("keydown", handleGlobalKeydown, true);
  window.removeEventListener("click", closeTransientOverlays);
  for (const unsub of unsubscribers) unsub();
  for (const timer of scratchTimers.values()) clearTimeout(timer);
  for (const timer of autoSaveTimers.values()) clearTimeout(timer);
  if (sessionSaveTimer) clearTimeout(sessionSaveTimer);
});

watch(showHiddenFiles, () => {
  for (const ws of workspaces.value) {
    ws.nodes = sortNodes(ws.nodes);
  }
});
</script>

<template>
  <div class="sol-ide">
    <div class="sol-ide-main">
      <!-- 左侧边栏：单行 40px 整合顶栏（与右侧标签栏完全对齐） -->
      <aside v-if="sidebarOpen" class="sol-sidebar" :style="{ width: `${sidebarWidth}px` }">
        <div class="sol-sidebar-header" @click.stop>
          <div class="sol-sidebar-header-left">
            <button
              type="button"
              class="sol-icon-button sol-icon-button-sm"
              :title="`折叠侧边栏 (${modPrefix}B)`"
              aria-label="折叠侧边栏"
              @click="
                sidebarOpen = false;
                schedulePersistSession();
              "
            >
              <PhSidebarSimple class="size-4" aria-hidden="true" />
            </button>

            <button
              type="button"
              class="sol-workspace-trigger"
              :class="{ 'is-open': workspaceMenuOpen }"
              :title="isDraftsWorkspace ? '切换草稿或工作区项目' : activeWorkspace?.displayPath"
              @click="workspaceMenuOpen = !workspaceMenuOpen"
            >
              <span class="sol-workspace-avatar" :class="{ 'is-draft': isDraftsWorkspace }">
                {{ activeWorkspaceBadge }}
              </span>
              <span class="truncate">
                {{ isDraftsWorkspace ? "速记草稿" : activeWorkspace?.name }}
              </span>
              <PhCaretDown class="size-3 shrink-0 opacity-65" aria-hidden="true" />
            </button>
          </div>

          <div class="flex shrink-0 items-center gap-0.5">
            <template v-if="isDraftsWorkspace">
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                :title="`新建速记草稿 (${modPrefix}N)`"
                aria-label="新建速记草稿"
                @click="createScratchpad('')"
              >
                <PhNotePencil class="size-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                title="新建草稿分组"
                aria-label="新建草稿分组"
                @click="openNewGroupDialog()"
              >
                <PhFolderPlus class="size-3.5" aria-hidden="true" />
              </button>
            </template>
            <template v-else-if="activeWorkspace">
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                title="新建文件"
                aria-label="新建文件"
                @click="openNewFileDialog(activeWorkspace, '')"
              >
                <PhFilePlus class="size-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                title="新建文件夹"
                aria-label="新建文件夹"
                @click="openNewFolderDialog(activeWorkspace, '')"
              >
                <PhFolderPlus class="size-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                title="刷新目录"
                aria-label="刷新目录"
                @click="refreshWorkspaceRoot(activeWorkspace)"
              >
                <PhArrowClockwise class="size-3.5" aria-hidden="true" />
              </button>
            </template>
            <button
              type="button"
              class="sol-icon-button sol-icon-button-sm"
              title="更多操作"
              aria-label="更多操作"
              @click="openSidebarMoreMenu($event)"
            >
              <PhDotsThree class="size-4" aria-hidden="true" />
            </button>
          </div>

          <!-- 工作区切换下拉菜单（参考 markdown-editor） -->
          <div v-if="workspaceMenuOpen" class="sol-workspace-menu">
            <button
              type="button"
              class="sol-workspace-item"
              :class="{ 'is-active': isDraftsWorkspace }"
              @click="switchWorkspace(DRAFTS_WORKSPACE_ID)"
            >
              <PhNotePencil class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate text-left">速记草稿</span>
              <span class="text-[11px] text-muted-foreground tabular-nums">
                {{ scratchpads.length }}
              </span>
              <PhCheck v-if="isDraftsWorkspace" class="size-3.5 shrink-0" aria-hidden="true" />
            </button>

            <div v-if="workspaces.length" class="sol-workspace-divider" />

            <div
              v-for="ws in workspaces"
              :key="ws.id"
              class="sol-workspace-line"
              :class="{ 'is-active': ws.id === activeWorkspaceId }"
            >
              <button
                type="button"
                class="sol-workspace-pick"
                :title="ws.displayPath"
                @click="switchWorkspace(ws.id)"
              >
                <PhFolder class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="flex min-w-0 flex-1 flex-col">
                  <span class="truncate">{{ ws.name }}</span>
                  <span class="truncate text-[10px] text-muted-foreground">
                    {{ ws.displayPath }}
                  </span>
                </span>
                <PhCheck
                  v-if="ws.id === activeWorkspaceId"
                  class="size-3.5 shrink-0"
                  aria-hidden="true"
                />
              </button>
              <button
                type="button"
                class="sol-workspace-remove"
                title="移除文件夹"
                @click.stop="removeWorkspace(ws)"
              >
                <PhX class="size-3" aria-hidden="true" />
              </button>
            </div>

            <div class="sol-workspace-divider" />

            <button type="button" class="sol-workspace-item" @click="openFolderPicker">
              <PhFolderPlus class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate text-left">添加文件夹…</span>
            </button>
            <button type="button" class="sol-workspace-item" @click="openFilePicker">
              <PhFilePlus class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate text-left">打开本地文件…</span>
            </button>
          </div>
        </div>

        <!-- 侧栏内容列表：当前激活的「速记草稿（支持分组与拖动）」或「文件夹项目（支持拖动移动）」 -->
        <ScrollArea class="sol-sidebar-scroll" type="auto">
          <div
            class="sol-sidebar-scroll-inner"
            @click.self="isDraftsWorkspace && (selectedScratchGroupId = null)"
          >
            <template v-if="isDraftsWorkspace">
              <ScratchTreeItem
                v-for="node in scratchTree"
                :key="`${node.kind}:${node.id}`"
                :node="node"
                :depth="0"
                :active-tab-id="activeTabId"
                :selected-group-id="selectedScratchGroupId"
                :renaming-kind="renamingScratchKind"
                :renaming-id="renamingScratchId"
                :renaming-value="renamingScratchValue"
                :dragging-key="draggingScratchKey"
                :drop-group-id="dropScratchGroupId"
                :drop-active="dropScratchValid"
                :badge-for="scratchLanguageBadge"
                :language-for="scratchEffectiveLanguage"
                @toggle-group="toggleScratchGroup"
                @select-group="selectedScratchGroupId = $event"
                @create-draft-in="(gid) => createScratchpad('', undefined, gid)"
                @open-draft="openScratchById($event, true)"
                @pin-draft="openScratchById($event, false)"
                @start-rename-group="startRenameGroup"
                @start-rename-draft="startRenameScratch"
                @delete-draft="deleteScratchpad"
                @group-context-menu="openScratchGroupContextMenu"
                @draft-context-menu="openScratchContextMenu"
                @pointer-down-node="beginScratchDrag"
                @update:renaming-value="renamingScratchValue = $event"
                @commit-rename="commitScratchRename"
                @cancel-rename="cancelScratchRename"
              />

              <div
                v-if="draggingScratch"
                class="sol-drop-root"
                :class="{ 'is-over': dropScratchValid && dropScratchGroupId === null }"
              >
                拖到此处移回根目录
              </div>

              <div v-if="!scratchTree.length" class="sol-sidebar-empty">
                <p class="mb-2">还没有速记草稿</p>
                <div class="flex justify-center gap-1.5">
                  <Button
                    size="sm"
                    variant="secondary"
                    class="h-7 text-xs"
                    @click="createScratchpad('')"
                  >
                    新建草稿
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    class="h-7 text-xs"
                    @click="openNewGroupDialog(null)"
                  >
                    新建分组
                  </Button>
                </div>
              </div>
            </template>

            <template v-else-if="activeWorkspace">
              <div v-if="activeWorkspace.loading" class="sol-tree-hint" style="padding-left: 16px">
                读取中…
              </div>
              <div
                v-else-if="activeWorkspace.error"
                class="sol-tree-hint text-destructive"
                style="padding-left: 16px"
              >
                {{ activeWorkspace.error }}
              </div>
              <template v-else>
                <FileTreeItem
                  v-for="node in activeWorkspace.nodes.filter((n) =>
                    isVisibleTreeEntry(n, showHiddenFiles),
                  )"
                  :key="node.path"
                  :node="node"
                  :depth="0"
                  :active-path="activeFolderRelativePath"
                  :show-hidden="showHiddenFiles"
                  :dragging-path="draggingFile?.path ?? ''"
                  :drop-target="dropFolderPath"
                  :drop-active="dropFolderValid"
                  :renaming-path="renamingFilePath"
                  :renaming-value="renamingFileValue"
                  @toggle="toggleDirectoryNode(activeWorkspace, $event)"
                  @open="openWorkspaceFile(activeWorkspace, $event.path, $event.name, true)"
                  @pin="openWorkspaceFile(activeWorkspace, $event.path, $event.name, false)"
                  @create-file="openNewFileDialog(activeWorkspace, $event.path)"
                  @pointer-down-node="
                    (target, event) =>
                      activeWorkspace && beginFileDrag(activeWorkspace, target, event)
                  "
                  @update:renaming-value="renamingFileValue = $event"
                  @commit-rename="
                    (target) =>
                      activeWorkspace && commitRenameWorkspaceFile(activeWorkspace, target)
                  "
                  @cancel-rename="renamingFilePath = ''"
                  @contextmenu="
                    (target, event) =>
                      activeWorkspace && openTreeContextMenu(activeWorkspace, target, event)
                  "
                />
                <div
                  v-if="draggingFile"
                  class="sol-drop-root"
                  :class="{ 'is-over': dropFolderValid && dropFolderPath === '' }"
                >
                  拖到此处移回工作区根目录
                </div>
              </template>
            </template>

            <div v-else class="sol-sidebar-empty">
              <p class="mb-2">尚未打开文件夹</p>
              <Button size="sm" variant="secondary" class="h-7 text-xs" @click="openFolderPicker">
                <PhFolderOpen class="mr-1.5 size-3.5" aria-hidden="true" />
                打开文件夹
              </Button>
            </div>
          </div>
        </ScrollArea>
      </aside>

      <!-- 拖拽调整宽度 -->
      <div
        v-if="sidebarOpen"
        class="sol-resizer"
        :class="{ 'is-dragging': resizingSidebar }"
        @pointerdown="startSidebarResize"
      />

      <!-- 右侧主工作区 -->
      <main class="sol-workspace-pane">
        <!-- 顶部 winc 风格胶囊标签条 -->
        <div class="sol-top-strip">
          <div v-if="!sidebarOpen" class="sol-top-left-actions">
            <button
              type="button"
              class="sol-icon-button"
              :title="`展开侧边栏 (${modPrefix}B)`"
              aria-label="展开侧边栏"
              @click="
                sidebarOpen = true;
                schedulePersistSession();
              "
            >
              <PhSidebarSimple class="size-4" aria-hidden="true" />
            </button>
          </div>

          <TabBar
            :tabs="tabSummaries"
            :active-id="activeTabId"
            @select="selectTab"
            @close="closeTab"
            @pin="pinTab"
            @create="createScratchpad('')"
            @reorder="reorderTabs"
            @contextmenu="openTabContextMenu"
          />

          <div class="sol-top-right-actions">
            <button
              v-if="activeTab?.fileKind === 'svg' && activeTab.svgAsSource"
              type="button"
              class="sol-zoom-pill"
              title="切换回 SVG 图形预览"
              @click="activeTab.svgAsSource = false"
            >
              预览图形
            </button>
            <button
              v-if="showCodeEditor"
              type="button"
              class="sol-icon-button"
              :class="{ 'is-active': minimapOpen }"
              :title="`代码缩略图预览 (${modPrefix}⇧M)`"
              aria-label="代码缩略图预览"
              @click="
                minimapOpen = !minimapOpen;
                schedulePersistSession();
              "
            >
              <PhMapTrifold class="size-3.5" aria-hidden="true" />
            </button>
            <button
              v-if="showCodeEditor"
              type="button"
              class="sol-icon-button"
              :title="
                activeTab?.source.kind === 'scratch'
                  ? `保存草稿 (${modPrefix}S)`
                  : `保存 (${modPrefix}S)`
              "
              @click="saveTab()"
            >
              <PhFloppyDisk class="size-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="sol-icon-button"
              :title="`全局搜索 (${modPrefix}K / ${modPrefix}⇧F)`"
              @click="openPalette('search')"
            >
              <PhMagnifyingGlass class="size-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="sol-icon-button"
              :title="`命令面板 (${modPrefix}⇧P)`"
              @click="openPalette('commands')"
            >
              <PhCommand class="size-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>

        <!-- 内容区 -->
        <div class="sol-editor-body">
          <div v-if="!activeTab" class="sol-center-panel">
            <p class="text-sm font-medium text-foreground">快速记录或浏览代码与二进制资源</p>
            <p class="max-w-sm text-xs text-muted-foreground">
              按 {{ modPrefix }}N 新建即开即写草稿，按 {{ modPrefix }}O
              打开代码或图片/PDF/二进制文件，按 {{ modPrefix }}K 全局搜索。
            </p>
            <div class="mt-2 flex flex-wrap justify-center gap-2">
              <Button size="sm" @click="createScratchpad('')">新建速记草稿</Button>
              <Button size="sm" variant="secondary" @click="openFolderPicker">打开文件夹</Button>
              <Button size="sm" variant="outline" @click="openFilePicker">打开文件</Button>
            </div>
          </div>

          <div v-else-if="activeTab.loading" class="sol-center-panel">
            <p class="text-xs text-muted-foreground">正在读取 {{ activeTab.name }}…</p>
          </div>

          <div v-else-if="activeTab.loadError" class="sol-center-panel">
            <PhWarningCircle class="size-8 text-muted-foreground" aria-hidden="true" />
            <p class="text-sm font-medium text-foreground">无法直接载入 {{ activeTab.name }}</p>
            <p class="max-w-md text-xs text-muted-foreground">{{ activeTab.loadError }}</p>
            <div v-if="activeTab.source.kind !== 'scratch'" class="mt-2 flex gap-2">
              <Button size="sm" variant="secondary" @click="openTabExternal(activeTab)">
                <PhArrowSquareOut class="mr-1.5 size-3.5" aria-hidden="true" />
                使用系统默认应用打开
              </Button>
              <Button size="sm" variant="outline" @click="revealTab(activeTab)">
                在文件管理器中显示
              </Button>
            </div>
          </div>

          <CodeEditorView
            v-else-if="showCodeEditor"
            ref="editorRef"
            :minimap-open="minimapOpen"
            :tab-id="activeTab.id"
            :model-value="activeTab.content"
            :language-id="activeEffectiveLanguageId"
            :tab-size="tabSize"
            :word-wrap="wordWrap"
            :font-size="fontSize"
            :initial-scroll-top="tabScrollTops.get(activeTab.id) ?? activeTab.scrollTop"
            @update:model-value="onEditorInput"
            @dirty="onEditorDirty"
            @cursor-change="cursor = $event"
            @save="saveTab()"
            @editor-context-menu="openEditorContextMenu"
          />

          <BinaryViewer
            v-else-if="activeTab.binaryBytes && activeTab.fileKind !== 'text'"
            :name="activeTab.name"
            :path-label="activeTab.pathLabel"
            :kind="activeTab.fileKind"
            :bytes="activeTab.binaryBytes"
            :can-reveal="activeTab.source.kind !== 'scratch'"
            :can-open-external="activeTab.source.kind !== 'scratch'"
            @reveal="revealTab(activeTab)"
            @open-external="openTabExternal(activeTab)"
            @open-source="activeTab.svgAsSource = true"
            @copy-text="(text, label) => copyToClipboard(text, label)"
          />
        </div>
      </main>
    </div>

    <!-- 底部状态栏 -->
    <footer class="sol-statusbar">
      <div class="sol-status-left">
        <span v-if="activeTab" class="truncate" :title="activeTab.pathLabel">
          {{ activeTab.pathLabel }}
        </span>
        <span v-if="activeTab && isActiveDirty" class="shrink-0 text-foreground">● 未保存</span>
        <span v-else-if="activeTab?.source.kind === 'scratch'" class="shrink-0 opacity-75">
          {{ activeTab.saveState === "saving" ? "自动保存中…" : "草稿已自动保存" }}
        </span>
      </div>

      <div v-if="activeTab" class="sol-status-right">
        <template v-if="showCodeEditor">
          <button
            type="button"
            class="sol-status-btn tabular-nums"
            :title="`跳转到指定行 (${modPrefix}G)`"
            @click="openPalette('goto')"
          >
            行 {{ cursor.line }}, 列 {{ cursor.column }}
            <span v-if="cursor.selectionLength > 0">（已选 {{ cursor.selectionLength }}）</span>
            <span v-if="cursor.selectionCount > 1">· {{ cursor.selectionCount }} 光标</span>
          </button>
          <button
            type="button"
            class="sol-status-btn"
            title="切换磁盘文件自动保存（同步写入插件配置）"
            @click="toggleAutoSave"
          >
            自动保存: {{ autoSave ? "开" : "关" }}
          </button>
          <button
            type="button"
            class="sol-status-btn"
            title="切换缩进空格数"
            @click="tabSize = tabSize === 2 ? 4 : 2"
          >
            空格: {{ tabSize }}
          </button>
          <button
            type="button"
            class="sol-status-btn"
            title="切换自动换行 (Alt+Z)"
            @click="wordWrap = !wordWrap"
          >
            换行: {{ wordWrap ? "开" : "关" }}
          </button>
          <span class="opacity-80">UTF-8</span>

          <!-- 优化后的语言选择弹出框 -->
          <div class="relative" @click.stop>
            <button
              type="button"
              data-lang-trigger
              class="sol-status-btn font-medium text-foreground"
              title="切换语法高亮语言"
              @click="toggleLanguagePicker"
            >
              <span
                class="sol-lang-dot"
                :style="{ backgroundColor: activeLanguageAccent }"
                aria-hidden="true"
              />
              <span>{{ activeLanguageDisplay }}</span>
            </button>

            <div
              v-if="languagePickerOpen"
              class="sol-lang-popover"
              role="listbox"
              @keydown="onLanguageKeydown"
            >
              <div class="sol-lang-search">
                <PhMagnifyingGlass
                  class="size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <input
                  ref="languageSearchRef"
                  v-model="languageFilter"
                  type="text"
                  class="sol-lang-search-input"
                  placeholder="搜索语言…"
                  spellcheck="false"
                />
              </div>
              <ScrollArea class="sol-lang-list" type="auto">
                <div class="sol-lang-list-inner">
                  <button
                    v-for="(item, idx) in languagePickerEntries"
                    :key="item.id"
                    type="button"
                    class="sol-lang-option"
                    :class="{
                      'is-selected': activeTab.languageId === item.id,
                      'is-highlighted': idx === languageHighlightIdx,
                    }"
                    @mouseenter="languageHighlightIdx = idx"
                    @click="setActiveLanguage(item.id)"
                  >
                    <PhSparkle
                      v-if="item.id === AUTO_LANGUAGE_ID"
                      class="size-3.5 shrink-0 text-sky-400"
                      aria-hidden="true"
                    />
                    <span
                      v-else
                      class="sol-lang-dot"
                      :style="{ backgroundColor: item.accentColor }"
                      aria-hidden="true"
                    />
                    <span class="min-w-0 flex-1 truncate">{{ item.label }}</span>
                    <span v-if="item.hint" class="sol-lang-ext">{{ item.hint }}</span>
                    <PhCheck
                      v-if="activeTab.languageId === item.id"
                      class="size-3.5 shrink-0 text-foreground"
                      aria-hidden="true"
                    />
                  </button>
                  <div v-if="!languagePickerEntries.length" class="sol-palette-empty py-5">
                    无匹配语言
                  </div>
                </div>
              </ScrollArea>
            </div>
          </div>
        </template>

        <template v-else-if="activeTab.binaryBytes">
          <span>二进制资源</span>
          <span class="tabular-nums">{{ formatByteSize(activeTab.binaryBytes.byteLength) }}</span>
        </template>
      </div>
    </footer>

    <!-- 快速跳转 / 命令面板 / 全局搜索 -->
    <CommandPalette
      :open="paletteOpen"
      :initial-mode="paletteMode"
      :files="paletteFiles"
      :commands="paletteCommands"
      :content-hits="contentHits"
      :searching-content="searchingContent"
      @close="paletteOpen = false"
      @open-file="handlePaletteOpenFile"
      @goto-line="(line) => editorRef?.gotoLine(line)"
      @search-content="runWorkspaceContentSearch"
    />

    <!-- 新建文件对话框（轻盈均衡比例） -->
    <Dialog :open="newFileDialogOpen" @update:open="newFileDialogOpen = $event">
      <DialogContent class="sol-dialog-clean sm:max-w-[380px]">
        <DialogHeader class="gap-1">
          <DialogTitle class="text-[14px]">新建文件</DialogTitle>
          <DialogDescription class="text-xs">
            {{ newFileParentDir ? `目标目录：${newFileParentDir}` : "将在工作区根目录创建文件" }}
          </DialogDescription>
        </DialogHeader>
        <form class="flex flex-col gap-3" @submit.prevent="confirmCreateFile">
          <Input
            v-model="newFileName"
            data-new-file-input
            class="h-9 text-[13px]"
            placeholder="例如 index.ts、notes.txt、config.json"
          />
          <p v-if="newFileError" class="text-xs text-destructive">{{ newFileError }}</p>
          <DialogFooter class="sol-dialog-footer-clean">
            <Button type="button" variant="outline" size="sm" @click="newFileDialogOpen = false">
              取消
            </Button>
            <Button type="submit" size="sm">创建</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    <!-- 新建文件夹对话框 -->
    <Dialog :open="newFolderDialogOpen" @update:open="newFolderDialogOpen = $event">
      <DialogContent class="sol-dialog-clean sm:max-w-[380px]">
        <DialogHeader class="gap-1">
          <DialogTitle class="text-[14px]">新建文件夹</DialogTitle>
          <DialogDescription class="text-xs">
            {{
              newFolderParentDir ? `目标目录：${newFolderParentDir}` : "将在工作区根目录创建文件夹"
            }}
          </DialogDescription>
        </DialogHeader>
        <form class="flex flex-col gap-3" @submit.prevent="confirmCreateFolder">
          <Input
            v-model="newFolderName"
            data-new-folder-input
            class="h-9 text-[13px]"
            placeholder="例如 components、utils、assets"
          />
          <p v-if="newFolderError" class="text-xs text-destructive">{{ newFolderError }}</p>
          <DialogFooter class="sol-dialog-footer-clean">
            <Button type="button" variant="outline" size="sm" @click="newFolderDialogOpen = false">
              取消
            </Button>
            <Button type="submit" size="sm">创建</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    <!-- 新建分组对话框 -->
    <Dialog :open="newGroupDialogOpen" @update:open="newGroupDialogOpen = $event">
      <DialogContent class="sol-dialog-clean sm:max-w-[380px]">
        <DialogHeader class="gap-1">
          <DialogTitle class="text-[14px]">新建草稿分组</DialogTitle>
          <DialogDescription class="text-xs">
            {{ newGroupParentLabel }}
          </DialogDescription>
        </DialogHeader>
        <form class="flex flex-col gap-3" @submit.prevent="confirmCreateGroup">
          <Input
            v-model="newGroupName"
            data-new-group-input
            class="h-9 text-[13px]"
            placeholder="例如 接口调试、SQL、临时片段"
          />
          <p v-if="newGroupError" class="text-xs text-destructive">{{ newGroupError }}</p>
          <DialogFooter class="sol-dialog-footer-clean">
            <Button type="button" variant="outline" size="sm" @click="newGroupDialogOpen = false">
              取消
            </Button>
            <Button type="submit" size="sm">创建</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    <!-- 拖拽移动浮标 -->
    <div
      v-if="dragPoint && dragGhostLabel"
      class="sol-drag-ghost"
      :style="{ left: `${dragPoint.x + 14}px`, top: `${dragPoint.y + 12}px` }"
    >
      <PhFolder
        v-if="dragGhostIsFolder"
        class="size-3.5 shrink-0 text-muted-foreground"
        aria-hidden="true"
      />
      <FileTypeIcon
        v-else-if="draggingScratch && draggingScratch.kind === 'draft'"
        kind="text"
        :language-id="scratchEffectiveLanguage(draggingScratch.record)"
        :name="draggingScratch.title"
        is-scratch
      />
      <FileTypeIcon v-else :name="dragGhostLabel" />
      <span class="truncate">{{ dragGhostLabel }}</span>
    </div>

    <!-- 右键菜单 -->
    <div
      v-if="contextMenu"
      class="sol-ctx-menu"
      :style="{ left: `${contextMenu.x}px`, top: `${contextMenu.y}px` }"
      @click.stop
    >
      <template v-for="(item, idx) in contextMenu.items" :key="idx">
        <div v-if="item.separator" class="sol-ctx-sep" />
        <button
          v-else
          type="button"
          class="sol-ctx-item"
          :class="{ 'is-danger': item.danger }"
          @click="
            contextMenu = null;
            item.run?.();
          "
        >
          {{ item.label }}
        </button>
      </template>
    </div>
  </div>
</template>
