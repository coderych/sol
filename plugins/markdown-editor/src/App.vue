<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Component } from "vue";
import { sol, type InvocationContext, type JsonValue, type PathItem } from "@sol/sdk";
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  Input,
  ScrollArea,
  Tabs,
  TabsList,
  TabsTrigger,
} from "@sol/ui";
import {
  PhArrowClockwise,
  PhArrowDown,
  PhArrowLineLeft,
  PhArrowLineRight,
  PhArrowSquareOut,
  PhArrowUp,
  PhArrowsClockwise,
  PhArrowsInLineVertical,
  PhArrowsInSimple,
  PhArrowsOutLineVertical,
  PhBookOpen,
  PhCaretDown,
  PhCaretRight,
  PhCheck,
  PhCode,
  PhCopy,
  PhCopySimple,
  PhCrosshair,
  PhDotsThree,
  PhEye,
  PhFilePlus,
  PhFileText,
  PhFloppyDisk,
  PhFolder,
  PhFolderOpen,
  PhFolderPlus,
  PhListBullets,
  PhMagnifyingGlass,
  PhNote,
  PhNotePencil,
  PhPencilSimpleLine,
  PhPushPin,
  PhRepeat,
  PhSidebarSimple,
  PhTarget,
  PhTextAa,
  PhTrash,
  PhX,
} from "@phosphor-icons/vue";
import BlockEditor from "./components/BlockEditor.vue";
import FileTreeItem from "./components/FileTreeItem.vue";
import TabBar from "./components/TabBar.vue";
import { computeAutoIndent, indentCodeSelection } from "./lib/code-folding.js";
import {
  extractImagesFromTransfer,
  resolveImageDisplayUrl,
  storeImageBlob,
  storeImageDataUrl,
} from "./lib/image-assets.js";
import { highlightCodeBlock } from "./lib/languages.js";
import type { BlockKindTarget } from "./lib/marktext-rules.js";
import {
  extractOutline,
  looksLikeMarkdown,
  renderMarkdown,
  type OutlineItem,
} from "./lib/markdown.js";
import {
  buildSearchRegex,
  findTextMatches,
  matchesFileName,
  replaceAllText,
  replaceSingleTextMatch,
  searchDocumentLines,
  shouldSkipSearchDirectory,
  splitHighlightSegments,
  type LineMatch,
  type SearchOptions,
} from "./lib/search.js";
import {
  NOTES_PREFIX,
  buildLibraryTree,
  countNotes,
  expandedGroups,
  findNode,
  groupMarkerKey,
  isUnderGroup,
  isWithin,
  nextAvailableName,
  noteKey,
  normalizeNoteName,
  replaceGroupPrefix,
  reparentPath,
  validateEntryName,
} from "./lib/notes.js";
import {
  createNodes,
  documentStats,
  isDocumentFile,
  isVisibleEntry,
  joinDisplayPath,
  joinRelativePath,
  lineStartOffset,
  offsetToPosition,
  pathSeparator,
  resolveRelativePath,
  sortNodes,
  validateFileName,
  type TreeNode,
} from "./lib/workspace.js";

const AUTO_SAVE_DELAY = 700;
const NOTES_WORKSPACE_ID = "notes";

type ViewMode = "typora" | "source" | "reading";
type SaveStatus = "idle" | "saving" | "saved" | "error";

type TabSource =
  | { kind: "folder"; workspaceId: string; token: string; relativePath: string }
  | { kind: "file"; token: string; relativePath: string }
  | { kind: "note"; key: string }
  | { kind: "scratch" };

interface OpenTab {
  id: string;
  name: string;
  /** 状态栏与标签提示里展示的完整路径。 */
  pathLabel: string;
  source: TabSource;
  content: string;
  savedContent: string;
  status: SaveStatus;
  error: string;
  savedAt: number | null;
  /** 切回标签时恢复的光标、源码滚动与整页滚动。 */
  caret: number;
  scrollTop: number;
  pageScroll: number;
  /** 预览标签：单击打开、下一次单击被替换，编辑或双击后固定。 */
  preview: boolean;
}

interface TabSeed {
  id: string;
  name: string;
  pathLabel: string;
  source: TabSource;
}

interface WorkspaceEntry {
  /** 文件夹工作区用 displayPath 作为稳定 id，跨会话一致。 */
  id: string;
  kind: "notes" | "folder";
  name: string;
  displayPath: string;
  token: string;
  nodes: TreeNode[];
  loading: boolean;
  error: string;
  /** 上次会话授权的文件夹，本次需要重新授权（files.restore 失败）。 */
  needsGrant: boolean;
}

interface DialogState {
  kind: "note" | "group" | "file" | "folder" | "save-scratch";
  title: string;
  hint: string;
  value: string;
  /** 新建目标的分组/目录路径。 */
  target: string;
  node?: TreeNode;
  tabId?: string;
}

interface TreeMenuState {
  x: number;
  y: number;
  node: TreeNode | null;
}

interface MenuItem {
  label?: string;
  icon?: Component;
  danger?: boolean;
  disabled?: boolean;
  /** 渲染成分隔线，忽略其余字段。 */
  divider?: boolean;
  run?: () => void;
}

function createNotesWorkspace(): WorkspaceEntry {
  return {
    id: NOTES_WORKSPACE_ID,
    kind: "notes",
    name: "我的笔记",
    displayPath: "我的笔记",
    token: "",
    nodes: [],
    loading: false,
    error: "",
    needsGrant: false,
  };
}

const context = ref<InvocationContext | null>(null);
const workspaces = ref<WorkspaceEntry[]>([createNotesWorkspace()]);
const activeWorkspaceId = ref(NOTES_WORKSPACE_ID);
const tabs = ref<OpenTab[]>([]);
const activeId = ref("");
const viewMode = ref<ViewMode>("typora");
const sidebarOpen = ref(false);
const sidebarWidth = ref(252);
const resizingSidebar = ref(false);
const sidebarTab = ref<"files" | "outline">("files");
const outlineOpen = ref(false);
const outlineFilter = ref("");
const outlineFilterRef = ref<HTMLInputElement | null>(null);
let hasInitializedSidebar = false;
const focusMode = ref(false);
const typewriterMode = ref(false);
const codeBlockSummary = ref({ total: 0, collapsed: 0 });
const settingsValues = ref<Record<string, JsonValue>>({});
const settingsRevision = ref(0);
const autoSave = ref(true);
const busy = ref(false);
const selectedGroup = ref("");
const selectedFolder = ref("");
const dialog = ref<DialogState | null>(null);
const dialogError = ref("");
const dialogBusy = ref(false);
const renamingPath = ref("");
const renamingValue = ref("");
const renamingBusy = ref(false);
const treeMenu = ref<TreeMenuState | null>(null);
const tabMenu = ref<{ x: number; y: number; tabId: string } | null>(null);
const workspaceMenuOpen = ref(false);
const draggingNode = ref<TreeNode | null>(null);
const dropTargetPath = ref("");
const dropValid = ref(false);
const blockMenu = ref<{ x: number; y: number } | null>(null);
const dragPoint = ref<{ x: number; y: number } | null>(null);
const editorRef = ref<InstanceType<typeof BlockEditor> | null>(null);
const cursor = ref({ line: 1, column: 1 });
const docScrollRef = ref<InstanceType<typeof ScrollArea> | null>(null);
const docContentRef = ref<HTMLElement | null>(null);
const sourceRef = ref<HTMLTextAreaElement | null>(null);

/* ---------- 文内搜索 & 全局搜索状态 ---------- */

interface GlobalSearchResult {
  id: string;
  workspaceId: string;
  workspaceName: string;
  workspaceKind: "notes" | "folder" | "scratch";
  name: string;
  relativePath: string;
  displayDir: string;
  nameMatched: boolean;
  matches: LineMatch[];
  seed: TabSeed;
}

const fileFindOpen = ref(false);
const fileFindQuery = ref("");
const fileFindCaseSensitive = ref(false);
const fileFindIndex = ref(0);
const fileFindCount = ref(0);
const fileFindInputRef = ref<HTMLInputElement | null>(null);
const fileReplaceExpanded = ref(false);
const fileReplaceQuery = ref("");
const fileReplaceInputRef = ref<HTMLInputElement | null>(null);

interface GlobalSearchFlatItem {
  key: string;
  result: GlobalSearchResult;
  match?: LineMatch;
}

const globalSearchOpen = ref(false);
const globalSearchQuery = ref("");
const globalSearchCaseSensitive = ref(false);
const globalSearchWholeWord = ref(false);
const globalSearchRegexp = ref(false);
const globalSearchInvalidRegex = ref(false);
const globalReplaceExpanded = ref(false);
const globalReplaceQuery = ref("");
const globalReplacing = ref(false);
const globalSearchScope = ref<"active" | "all">("active");
const globalSearchBusy = ref(false);
const globalSearchResults = ref<GlobalSearchResult[]>([]);
const globalSearchActiveIndex = ref(0);
const globalSearchInputRef = ref<HTMLInputElement | null>(null);
const globalReplaceInputRef = ref<HTMLInputElement | null>(null);
const globalSearchBodyRef = ref<HTMLElement | null>(null);
let globalSearchTimer: ReturnType<typeof setTimeout> | undefined;
let globalSearchSeq = 0;

const globalSearchOptions = computed<SearchOptions>(() => ({
  caseSensitive: globalSearchCaseSensitive.value,
  wholeWord: globalSearchWholeWord.value,
  regexp: globalSearchRegexp.value,
}));

const globalMatchTotal = computed(() =>
  globalSearchResults.value.reduce((sum, item) => sum + item.matches.length, 0),
);

const globalSearchFlatItems = computed<GlobalSearchFlatItem[]>(() => {
  const items: GlobalSearchFlatItem[] = [];
  for (const result of globalSearchResults.value) {
    if (result.matches.length) {
      for (const match of result.matches) {
        items.push({ key: `${result.id}:${match.start}`, result, match });
      }
    } else {
      items.push({ key: `${result.id}:file`, result });
    }
  }
  return items;
});

const globalSearchIndexMap = computed(() => {
  const map = new Map<string, number>();
  globalSearchFlatItems.value.forEach((item, index) => map.set(item.key, index));
  return map;
});

const saveTimers = new Map<string, ReturnType<typeof setTimeout>>();
const unsubscribers: Array<() => void> = [];
let preferencesLoaded = false;
let scratchSeq = 0;

const viewModes = [
  { value: "typora" as ViewMode, label: "预览编辑", icon: PhTextAa },
  { value: "source" as ViewMode, label: "源码", icon: PhCode },
  { value: "reading" as ViewMode, label: "阅读", icon: PhEye },
];

const activeWorkspace = computed(
  () => workspaces.value.find((entry) => entry.id === activeWorkspaceId.value) ?? null,
);

const isLibrary = computed(() => activeWorkspace.value?.kind === "notes");

const visibleWorkspaceNodes = computed(() => {
  const workspace = activeWorkspace.value;
  if (!workspace) return [];
  if (workspace.kind === "notes") return workspace.nodes;
  return workspace.nodes.filter((node) => isVisibleEntry(node));
});

const folderWorkspaces = computed(() =>
  workspaces.value.filter((entry) => entry.kind === "folder"),
);

/** 笔记库支持笔记与分组拖放，外部文件夹支持文件跨目录拖放。 */
const canDragNodes = computed(() =>
  Boolean(activeWorkspace.value && !activeWorkspace.value.needsGrant),
);

const activeTab = computed(() => tabs.value.find((tab) => tab.id === activeId.value) ?? null);

const tabSummaries = computed(() =>
  tabs.value.map((tab) => ({
    id: tab.id,
    name: tab.name,
    pathLabel: tab.pathLabel,
    dirty: tab.content !== tab.savedContent,
    preview: tab.preview,
    sourceKind: tab.source.kind,
  })),
);

const activeRelative = computed(() => {
  const tab = activeTab.value;
  const workspace = activeWorkspace.value;
  if (!tab || !workspace) return "";
  if (workspace.kind === "notes") {
    return tab.source.kind === "note" ? tab.source.key.slice(NOTES_PREFIX.length) : "";
  }
  return tab.source.kind === "folder" && tab.source.workspaceId === workspace.id
    ? tab.source.relativePath
    : "";
});

const outline = computed<OutlineItem[]>(() =>
  activeTab.value ? extractOutline(activeTab.value.content) : [],
);

const filteredOutline = computed(() => {
  const q = outlineFilter.value.trim().toLowerCase();
  if (!q) return outline.value;
  return outline.value.filter((item) => item.text.toLowerCase().includes(q));
});

function countTreeFiles(nodes: TreeNode[]): number {
  let total = 0;
  for (const node of nodes) {
    if (node.kind === "file") total += 1;
    else if (node.children) total += countTreeFiles(node.children);
  }
  return total;
}

const libraryNoteCount = computed(() => {
  const lib = workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID);
  return lib ? countTreeFiles(lib.nodes) : 0;
});

watch(outlineOpen, (open) => {
  if (open) {
    outlineFilter.value = "";
    void nextTick(() => outlineFilterRef.value?.focus());
  }
});

const stats = computed(() => documentStats(activeTab.value?.content ?? ""));

const previewHtml = computed(() =>
  viewMode.value === "reading" ? renderMarkdown(activeTab.value?.content ?? "", highlightCode) : "",
);

const saveLabel = computed(() => {
  const tab = activeTab.value;
  if (!tab) return "";
  if (tab.source.kind === "scratch") {
    return tab.content ? "临时笔记 · 未保存" : "临时笔记";
  }
  if (tab.status === "saving") return "保存中…";
  if (tab.status === "error") return "保存失败";
  if (tab.content !== tab.savedContent) return "未保存";
  return "已保存";
});

const dialogConfirmLabel = computed(() =>
  dialog.value?.kind === "save-scratch" ? "保存" : "创建",
);

const tabMenuItems = computed<MenuItem[]>(() => {
  const menu = tabMenu.value;
  if (!menu) return [];
  const tab = tabs.value.find((item) => item.id === menu.tabId);
  if (!tab) return [];
  const index = tabs.value.findIndex((item) => item.id === tab.id);
  const ids = tabs.value.map((item) => item.id);
  const items: MenuItem[] = [];
  if (tab.source.kind === "scratch") {
    items.push(
      { label: "保存到我的笔记", icon: PhFloppyDisk, run: () => openSaveScratchDialog(tab) },
      { label: "另存为…", icon: PhFloppyDisk, run: () => void saveTabAs(tab) },
      { divider: true },
    );
  } else if (tab.preview) {
    items.push(
      { label: "固定标签", icon: PhPushPin, run: () => pinTab(tab.id) },
      { divider: true },
    );
  }
  items.push(
    { label: "关闭", icon: PhX, run: () => void closeTab(tab.id) },
    {
      label: "关闭其他",
      icon: PhX,
      disabled: tabs.value.length < 2,
      run: () => void closeExcept(new Set([tab.id])),
    },
    {
      label: "关闭左侧标签",
      icon: PhArrowLineLeft,
      disabled: index <= 0,
      run: () => void closeExcept(new Set(ids.slice(index))),
    },
    {
      label: "关闭右侧标签",
      icon: PhArrowLineRight,
      disabled: index < 0 || index >= ids.length - 1,
      run: () => void closeExcept(new Set(ids.slice(0, index + 1))),
    },
    { label: "全部关闭", icon: PhX, run: () => void closeExcept(new Set()) },
  );
  if (tab.source.kind !== "scratch") {
    items.push(
      { divider: true },
      { label: "另存为…", icon: PhFloppyDisk, run: () => void saveTabAs(tab) },
      { label: "复制路径", icon: PhCopy, run: () => void copyNotice(tab.pathLabel) },
    );
  }
  return items;
});

const blockMenuItems = computed<MenuItem[]>(() => {
  if (!blockMenu.value) return [];
  const targets: Array<[string, BlockKindTarget]> = [
    ["正文", "paragraph"],
    ["标题 1", "h1"],
    ["标题 2", "h2"],
    ["标题 3", "h3"],
    ["引用", "quote"],
    ["无序列表", "ul"],
    ["有序列表", "ol"],
    ["任务列表", "task"],
    ["代码块", "code"],
  ];
  return [
    ...targets.map(([label, kind]) => ({
      label,
      run: () => transformBlock(kind),
    })),
    { divider: true },
    { label: "插入表格", run: () => transformBlock("table") },
    { label: "插入分隔线", run: () => transformBlock("hr") },
  ];
});

const treeMenuItems = computed<MenuItem[]>(() => {
  const menu = treeMenu.value;
  const workspace = activeWorkspace.value;
  if (!menu || !workspace) return [];
  const node = menu.node;
  if (!node) {
    if (workspace.kind === "notes") {
      return [
        { label: "新建笔记", icon: PhNotePencil, run: () => openNoteDialog("") },
        { label: "新建分组", icon: PhFolderPlus, run: () => openGroupDialog("") },
        { divider: true },
        { label: "全部折叠", icon: PhArrowsInSimple, run: () => collapseAllNodes(workspace.nodes) },
        { label: "刷新笔记库", icon: PhArrowClockwise, run: () => void reloadWorkspace() },
      ];
    }
    return [
      { label: "新建文件", icon: PhFilePlus, run: () => openFileDialog("") },
      { label: "新建文件夹", icon: PhFolderPlus, run: () => openFolderDialog("") },
      { divider: true },
      { label: "全部折叠", icon: PhArrowsInSimple, run: () => collapseAllNodes(workspace.nodes) },
      { label: "刷新文件夹", icon: PhArrowClockwise, run: () => void reloadWorkspace() },
      { label: "在文件夹中显示", icon: PhArrowSquareOut, run: () => void revealWorkspace() },
    ];
  }
  if (workspace.kind === "notes") {
    if (node.kind === "file") {
      const displayPath = `我的笔记/${node.path.replace(/\.md$/i, "")}`;
      const items: MenuItem[] = [
        { label: "打开", icon: PhFileText, run: () => void openNode(node, false) },
        { label: "在新窗口打开", icon: PhArrowSquareOut, run: () => void handleOpenNew(node) },
        { label: "创建副本", icon: PhCopySimple, run: () => void duplicateNote(node) },
        { label: "另存到本地…", icon: PhFloppyDisk, run: () => void saveNodeAsLocal(node) },
        { divider: true },
        { label: "重命名", icon: PhPencilSimpleLine, run: () => startInlineRename(node) },
      ];
      if (parentOf(node.path)) {
        items.push({
          label: "移到根目录",
          icon: PhFolderOpen,
          run: () => void moveEntry(node, ""),
        });
      }
      items.push(
        { label: "复制路径", icon: PhCopy, run: () => void copyNotice(displayPath) },
        {
          label: "复制名称",
          icon: PhCopy,
          run: () => void copyTextNotice(node.name, "已复制名称"),
        },
        { divider: true },
        { label: "删除", icon: PhTrash, danger: true, run: () => void deleteNote(node) },
      );
      return items;
    }
    const items: MenuItem[] = [
      { label: "新建笔记", icon: PhNotePencil, run: () => openNoteDialog(node.path) },
      { label: "新建分组", icon: PhFolderPlus, run: () => openGroupDialog(node.path) },
      {
        label: node.expanded ? "折叠分组" : "展开分组",
        icon: PhFolderOpen,
        run: () => void handleToggle(node),
      },
      { divider: true },
      { label: "重命名", icon: PhPencilSimpleLine, run: () => startInlineRename(node) },
    ];
    if (parentOf(node.path)) {
      items.push({
        label: "移到根目录",
        icon: PhFolderOpen,
        run: () => void moveEntry(node, ""),
      });
    }
    items.push(
      { label: "复制路径", icon: PhCopy, run: () => void copyNotice(`我的笔记/${node.path}`) },
      { divider: true },
      { label: "删除分组", icon: PhTrash, danger: true, run: () => void deleteGroup(node) },
    );
    return items;
  }
  const fullPath = joinDisplayPath(workspace.displayPath, node.path, separatorOf(workspace));
  if (node.kind === "file") {
    const items: MenuItem[] = [
      { label: "打开", icon: PhFileText, run: () => void openNode(node, false) },
      { label: "在新窗口打开", icon: PhArrowSquareOut, run: () => void handleOpenNew(node) },
      { label: "创建副本", icon: PhCopySimple, run: () => void duplicateFolderFile(node) },
      { label: "另存为…", icon: PhFloppyDisk, run: () => void saveNodeAsLocal(node) },
      { divider: true },
      { label: "重命名", icon: PhPencilSimpleLine, run: () => startInlineRename(node) },
    ];
    if (parentOf(node.path)) {
      items.push({
        label: "移到根目录",
        icon: PhFolderOpen,
        run: () => void moveEntry(node, ""),
      });
    }
    items.push(
      { label: "复制完整路径", icon: PhCopy, run: () => void copyNotice(fullPath) },
      {
        label: "复制相对路径",
        icon: PhCopy,
        run: () => void copyTextNotice(node.path, "已复制相对路径"),
      },
      {
        label: "复制文件名",
        icon: PhCopy,
        run: () => void copyTextNotice(node.name, "已复制文件名"),
      },
      { label: "在文件夹中显示", icon: PhArrowSquareOut, run: () => void revealWorkspace() },
      { divider: true },
      {
        label: "移入回收站",
        icon: PhTrash,
        danger: true,
        run: () => void deleteFolderFile(node, false),
      },
      {
        label: "永久删除",
        icon: PhTrash,
        danger: true,
        run: () => void deleteFolderFile(node, true),
      },
    );
    return items;
  }
  return [
    { label: "在此新建文件", icon: PhFilePlus, run: () => openFileDialog(node.path) },
    { label: "在此新建文件夹", icon: PhFolderPlus, run: () => openFolderDialog(node.path) },
    { divider: true },
    {
      label: node.expanded ? "折叠目录" : "展开目录",
      icon: PhFolderOpen,
      run: () => void handleToggle(node),
    },
    { label: "刷新文件夹", icon: PhArrowClockwise, run: () => void reloadWorkspace() },
    { divider: true },
    { label: "复制完整路径", icon: PhCopy, run: () => void copyNotice(fullPath) },
    {
      label: "复制相对路径",
      icon: PhCopy,
      run: () => void copyTextNotice(node.path, "已复制相对路径"),
    },
    {
      label: "复制文件夹名",
      icon: PhCopy,
      run: () => void copyTextNotice(node.name, "已复制文件夹名"),
    },
    { label: "在文件夹中显示", icon: PhArrowSquareOut, run: () => void revealWorkspace() },
    { divider: true },
    {
      label: "移入回收站",
      icon: PhTrash,
      danger: true,
      run: () => void deleteFolderDirectory(node, false),
    },
    {
      label: "永久删除文件夹",
      icon: PhTrash,
      danger: true,
      run: () => void deleteFolderDirectory(node, true),
    },
  ];
});

function highlightCode(code: string, language: string): string {
  return highlightCodeBlock(code, language);
}

const allCodeBlocksCollapsed = computed(
  () =>
    codeBlockSummary.value.total > 0 &&
    codeBlockSummary.value.collapsed === codeBlockSummary.value.total,
);

function onCodeBlocksChange(payload: { total: number; collapsed: number }): void {
  codeBlockSummary.value = payload;
}

function toggleFoldAllCodeBlocks(): void {
  const nextCollapsed = !allCodeBlocksCollapsed.value;
  if (viewMode.value === "typora") {
    editorRef.value?.foldAllCodeBlocks(nextCollapsed);
    return;
  }
  if (viewMode.value === "reading") {
    const blocks = docContentRef.value?.querySelectorAll<HTMLElement>(".sol-code-block.is-reading");
    if (!blocks?.length) return;
    blocks.forEach((block) => setReadingCodeBlockCollapsed(block, nextCollapsed));
    syncReadingCodeBlockSummary();
  }
}

function setReadingCodeBlockCollapsed(block: HTMLElement, collapsed: boolean): void {
  block.dataset.collapsed = String(collapsed);
  const foldBtn = block.querySelector<HTMLButtonElement>("[data-code-fold]");
  if (foldBtn) {
    foldBtn.setAttribute("aria-expanded", String(!collapsed));
    foldBtn.setAttribute("aria-label", collapsed ? "展开代码块" : "折叠代码块");
    foldBtn.title = collapsed ? "展开代码块" : "折叠代码块";
  }
}

function hydrateReadingImages(): void {
  const root = docContentRef.value;
  if (!root) return;
  const imgs = root.querySelectorAll<HTMLImageElement>("img[data-sol-img]");
  imgs.forEach((img) => {
    const ref = img.dataset.solImg;
    if (!ref || img.dataset.solImgLoaded === ref) return;
    img.dataset.solImgLoaded = ref;
    void resolveImageDisplayUrl(ref).then((url) => {
      if (url && img.dataset.solImg === ref) {
        img.src = url;
      }
    });
  });
}

function syncReadingCodeBlockSummary(): void {
  const blocks = docContentRef.value?.querySelectorAll<HTMLElement>(".sol-code-block.is-reading");
  if (!blocks?.length) {
    codeBlockSummary.value = { total: 0, collapsed: 0 };
    return;
  }
  let collapsed = 0;
  blocks.forEach((b) => {
    if (b.dataset.collapsed === "true") collapsed += 1;
  });
  codeBlockSummary.value = { total: blocks.length, collapsed };
}

function messageOf(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

async function notify(message: string, tone: "info" | "success" | "error" = "info"): Promise<void> {
  await sol.ui.toast({ message, tone }).catch(() => {});
}

async function copyTextNotice(value: string, label: string): Promise<void> {
  if (await copyText(value)) await notify(label, "success");
  else await notify("复制失败，请手动复制", "error");
}

async function copyNotice(value: string): Promise<void> {
  await copyTextNotice(value, "已复制路径");
}

function callOptions() {
  return context.value ? { invocationId: context.value.invocationId } : {};
}

function separatorOf(workspace: WorkspaceEntry): string {
  return workspace.kind === "notes" ? "/" : pathSeparator(workspace.displayPath);
}

function parentOf(path: string): string {
  const index = path.lastIndexOf("/");
  return index < 0 ? "" : path.slice(0, index);
}

/** 相对路径下的分组归属判断（selectedGroup 等没有 `notes/` 前缀）。 */
function insideGroup(path: string, group: string): boolean {
  return path === group || path.startsWith(`${group}/`);
}

const isMac =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
const modPrefix = isMac ? "⌘" : "Ctrl+";
const modShiftPrefix = isMac ? "⌘⇧" : "Ctrl+Shift+";

function readPreferences(values: Record<string, JsonValue>, revision?: number): void {
  if (typeof revision === "number") settingsRevision.value = revision;
  settingsValues.value = { ...values };
  autoSave.value = values.autoSave !== false;
  if (!preferencesLoaded) {
    const mode = values.defaultView;
    if (mode === "source" || mode === "reading" || mode === "typora") viewMode.value = mode;
  }
  preferencesLoaded = true;
}

async function applySettings(): Promise<void> {
  try {
    const snapshot = await sol.settings.get<Record<string, JsonValue>>(callOptions());
    readPreferences(snapshot.values, snapshot.revision);
  } catch {
    // 设置读取失败时按默认偏好工作。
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
    readPreferences(updated.values, updated.revision);
  } catch {
    const latest = await sol.settings
      .get<Record<string, JsonValue>>(callOptions())
      .catch(() => null);
    if (latest) {
      settingsRevision.value = latest.revision;
      settingsValues.value = { ...latest.values, autoSave: next };
      void sol.settings
        .set(settingsValues.value, { expectedRevision: latest.revision })
        .then((snap) => readPreferences(snap.values, snap.revision))
        .catch(() => {});
    }
  }
  if (next) flushAll();
  await notify(next ? "已开启自动保存" : `已关闭自动保存（手动 ${modPrefix}S 保存）`);
}

function startSidebarResize(event: PointerEvent): void {
  resizingSidebar.value = true;
  const startX = event.clientX;
  const startWidth = sidebarWidth.value;
  const onMove = (moveEvent: PointerEvent) => {
    sidebarWidth.value = Math.max(180, Math.min(440, startWidth + (moveEvent.clientX - startX)));
  };
  const onUp = () => {
    resizingSidebar.value = false;
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
}

async function loadLibrary(expanded?: Set<string>): Promise<void> {
  const entry = workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID);
  if (!entry) return;
  const keep = expanded ?? expandedGroups(entry.nodes);
  entry.loading = true;
  entry.error = "";
  try {
    const keys = await sol.storage.fileList(NOTES_PREFIX, callOptions());
    entry.nodes = buildLibraryTree(keys, keep);
  } catch (cause) {
    entry.error = messageOf(cause);
  } finally {
    entry.loading = false;
  }
}

function errorCodeOf(cause: unknown): string {
  return cause && typeof cause === "object" && "code" in cause
    ? String((cause as { code?: unknown }).code ?? "")
    : "";
}

async function restoreFolderGrant(entry: WorkspaceEntry): Promise<boolean> {
  try {
    const granted = await sol.files.restore(
      { displayPath: entry.displayPath, write: true },
      callOptions(),
    );
    entry.token = granted.pathToken;
    entry.needsGrant = false;
    entry.error = "";
    return true;
  } catch (cause) {
    if (errorCodeOf(cause) === "TARGET_CHANGED") {
      entry.needsGrant = false;
      entry.error = "文件夹不存在或已移动";
    } else {
      entry.needsGrant = true;
      entry.error = "文件夹需要重新授权后才能访问";
    }
    return false;
  }
}

async function loadFolderWorkspace(entry: WorkspaceEntry): Promise<void> {
  entry.loading = true;
  entry.error = "";
  try {
    if (!entry.token && !(await restoreFolderGrant(entry))) return;
    try {
      entry.nodes = createNodes(await sol.files.list(entry.token, "", callOptions()), "");
    } catch (cause) {
      // 会话重启或令牌失效时，先尝试凭宿主授权记忆静默恢复令牌再重试一次。
      if (errorCodeOf(cause) === "PERMISSION_DENIED" && (await restoreFolderGrant(entry))) {
        entry.nodes = createNodes(await sol.files.list(entry.token, "", callOptions()), "");
      } else {
        throw cause;
      }
    }
  } catch (cause) {
    entry.error = messageOf(cause);
  } finally {
    entry.loading = false;
  }
}

/* ---------- 文件夹工作区持久化 ---------- */

const WORKSPACE_FILE_KEY = "workspace/folders.json";
const SCRATCH_SESSION_KEY = "session/scratch-notes.json";
let scratchPersistTimer: ReturnType<typeof setTimeout> | undefined;

interface PersistedScratchTab {
  id: string;
  name: string;
  content: string;
}

function persistScratchTabsNow(): void {
  if (scratchPersistTimer) {
    clearTimeout(scratchPersistTimer);
    scratchPersistTimer = undefined;
  }
  const scratchList: PersistedScratchTab[] = tabs.value
    .filter((tab) => tab.source.kind === "scratch")
    .map((tab) => ({ id: tab.id, name: tab.name, content: tab.content }));
  const activeScratch = tabs.value.find(
    (tab) => tab.id === activeId.value && tab.source.kind === "scratch",
  );
  void sol.storage
    .fileWrite(
      SCRATCH_SESSION_KEY,
      JSON.stringify({ tabs: scratchList, activeId: activeScratch?.id ?? "" }),
      callOptions(),
    )
    .catch(() => {});
}

function schedulePersistScratchTabs(): void {
  if (scratchPersistTimer) clearTimeout(scratchPersistTimer);
  scratchPersistTimer = setTimeout(() => {
    persistScratchTabsNow();
  }, 350);
}

async function restoreScratchTabs(): Promise<boolean> {
  let raw: string | null;
  try {
    raw = await sol.storage.fileRead(SCRATCH_SESSION_KEY, callOptions());
  } catch {
    return false;
  }
  if (!raw) return false;
  try {
    const parsed = JSON.parse(raw) as {
      tabs?: Array<{ id?: string; name?: string; content?: string }>;
      activeId?: string;
    };
    const items = Array.isArray(parsed?.tabs) ? parsed.tabs : [];
    if (!items.length) return false;
    const restored: OpenTab[] = [];
    for (const item of items) {
      const name = typeof item?.name === "string" && item.name ? item.name : "临时笔记";
      const content = typeof item?.content === "string" ? item.content : "";
      const id = `scratch:${++scratchSeq}`;
      restored.push({
        id,
        name,
        pathLabel: name,
        source: { kind: "scratch" },
        content,
        savedContent: "",
        status: "idle",
        error: "",
        savedAt: null,
        caret: 0,
        scrollTop: 0,
        pageScroll: 0,
        preview: false,
      });
    }
    tabs.value = [...tabs.value, ...restored];
    const matchIndex = items.findIndex((item) => item?.id && item.id === parsed.activeId);
    const target = restored[matchIndex >= 0 ? matchIndex : 0];
    if (target && !activeId.value) activeId.value = target.id;
    return restored.length > 0;
  } catch {
    return false;
  }
}

/** 文件夹列表只存名称与路径；令牌由宿主授权记忆在下次会话恢复。 */
async function persistFolders(): Promise<void> {
  const folders = workspaces.value
    .filter((entry) => entry.kind === "folder")
    .map((entry) => ({ name: entry.name, displayPath: entry.displayPath }));
  try {
    await sol.storage.fileWrite(WORKSPACE_FILE_KEY, JSON.stringify(folders), {
      ...callOptions(),
      scope: "device",
    });
  } catch {
    // 保存失败不影响当前会话；下次添加时会再尝试。
  }
}

/** 启动时恢复上次会话的文件夹：宿主凭授权记忆自动续签令牌，避免重复添加或重复授权。 */
async function restoreFolders(): Promise<void> {
  let text: string | null;
  try {
    text = await sol.storage.fileRead(WORKSPACE_FILE_KEY, {
      ...callOptions(),
      scope: "device",
    });
  } catch {
    return;
  }
  if (!text) return;
  let folders: Array<{ name?: string; displayPath?: string }>;
  try {
    const parsed: unknown = JSON.parse(text);
    if (!Array.isArray(parsed)) return;
    folders = parsed as Array<{ name?: string; displayPath?: string }>;
  } catch {
    return;
  }
  const restored: WorkspaceEntry[] = [];
  for (const folder of folders) {
    const displayPath = typeof folder?.displayPath === "string" ? folder.displayPath : "";
    if (!displayPath) continue;
    const existing = workspaces.value.find(
      (workspace) => workspace.kind === "folder" && workspace.displayPath === displayPath,
    );
    if (existing) {
      if (!existing.token || existing.needsGrant) await restoreFolderGrant(existing);
      continue;
    }
    const entry: WorkspaceEntry = {
      id: displayPath,
      kind: "folder",
      name: typeof folder.name === "string" && folder.name ? folder.name : displayPath,
      displayPath,
      token: "",
      nodes: [],
      loading: false,
      error: "",
      needsGrant: false,
    };
    await restoreFolderGrant(entry);
    restored.push(entry);
  }
  if (restored.length) workspaces.value = [...workspaces.value, ...restored];
}

async function reloadWorkspace(entry?: WorkspaceEntry | null): Promise<void> {
  const workspace = entry ?? activeWorkspace.value;
  if (!workspace) return;
  if (workspace.kind === "notes") await loadLibrary();
  else await loadFolderWorkspace(workspace);
}

async function addFolder(): Promise<void> {
  workspaceMenuOpen.value = false;
  if (busy.value) return;
  busy.value = true;
  try {
    const items = await sol.files.select(
      { mode: "directory", multiple: false, access: "read-write" },
      callOptions(),
    );
    const item = items[0];
    if (!item) return;
    const existing = workspaces.value.find(
      (workspace) => workspace.kind === "folder" && workspace.displayPath === item.displayPath,
    );
    if (existing) {
      // 重新授权后同一个文件夹直接恢复，不再重复追加。
      existing.token = item.pathToken;
      existing.needsGrant = false;
      existing.error = "";
      activeWorkspaceId.value = existing.id;
      sidebarTab.value = "files";
      sidebarOpen.value = true;
      void persistFolders();
      await loadFolderWorkspace(existing);
      return;
    }
    const entry: WorkspaceEntry = {
      id: item.displayPath,
      kind: "folder",
      name: item.name || item.displayPath,
      displayPath: item.displayPath,
      token: item.pathToken,
      nodes: [],
      loading: true,
      error: "",
      needsGrant: false,
    };
    workspaces.value = [...workspaces.value, entry];
    activeWorkspaceId.value = entry.id;
    sidebarTab.value = "files";
    sidebarOpen.value = true;
    void persistFolders();
    // 数组里拿到的是响应式代理；直接改原始 entry 不会触发界面更新。
    const created = workspaces.value.find((workspace) => workspace.id === entry.id);
    if (created) await loadFolderWorkspace(created);
  } catch (cause) {
    await notify(`添加文件夹失败：${messageOf(cause)}`, "error");
  } finally {
    busy.value = false;
  }
}

function removeWorkspace(id: string): void {
  const workspace = workspaces.value.find((entry) => entry.id === id);
  if (!workspace || workspace.kind !== "folder") return;
  workspaces.value = workspaces.value.filter((entry) => entry.id !== id);
  if (activeWorkspaceId.value === id) {
    activeWorkspaceId.value = NOTES_WORKSPACE_ID;
    selectedFolder.value = "";
  }
  void persistFolders();
}

async function switchWorkspace(id: string): Promise<void> {
  workspaceMenuOpen.value = false;
  if (!workspaces.value.some((entry) => entry.id === id)) return;
  activeWorkspaceId.value = id;
  sidebarTab.value = "files";
  selectedFolder.value = "";
  const workspace = activeWorkspace.value;
  if (workspace?.kind === "notes" && !workspace.nodes.length && !workspace.loading) {
    await loadLibrary();
    return;
  }
  // 恢复过的文件夹首次切入时自动续签并补加载目录树。
  if (workspace?.kind === "folder" && !workspace.loading) {
    if (!workspace.token) await restoreFolderGrant(workspace);
    if (!workspace.needsGrant && !workspace.nodes.length && !workspace.error) {
      await loadFolderWorkspace(workspace);
    }
  }
}

async function handleToggle(node: TreeNode): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || node.kind !== "directory") return;
  node.expanded = !node.expanded;
  if (workspace.kind === "notes") {
    selectedGroup.value = node.path;
    return;
  }
  selectedFolder.value = node.path;
  if (!node.expanded || node.children !== null) return;
  node.loading = true;
  node.error = "";
  try {
    const entries = await sol.files.list(workspace.token, node.path, callOptions());
    node.children = createNodes(entries, node.path);
  } catch (cause) {
    node.error = messageOf(cause);
  } finally {
    node.loading = false;
  }
}

function handleOpen(node: TreeNode): void {
  void openNode(node, true);
}

function handlePin(node: TreeNode): void {
  void openNode(node, false);
}

async function openNode(node: TreeNode, preview: boolean): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || node.kind !== "file") return;
  if (workspace.kind === "notes") {
    selectedGroup.value = parentOf(node.path);
    const key = `${NOTES_PREFIX}${node.path}`;
    await openTab(
      {
        id: `note:${key}`,
        name: node.name,
        pathLabel: `我的笔记/${node.path.replace(/\.md$/i, "")}`,
        source: { kind: "note", key },
      },
      preview,
    );
    return;
  }
  selectedFolder.value = parentOf(node.path);
  await openTab(
    {
      id: `folder:${workspace.id}:${node.path}`,
      name: node.name,
      pathLabel: joinDisplayPath(workspace.displayPath, node.path, separatorOf(workspace)),
      source: {
        kind: "folder",
        workspaceId: workspace.id,
        token: workspace.token,
        relativePath: node.path,
      },
    },
    preview,
  );
}

async function openInNewWindow(node: TreeNode): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || node.kind !== "file") return;
  const args: JsonValue =
    workspace.kind === "notes"
      ? { note: node.path }
      : { folder: workspace.displayPath, file: node.path };
  try {
    await sol.window.create({ args }, callOptions());
  } catch (cause) {
    await notify(`新窗口打开失败：${messageOf(cause)}`, "error");
  }
}

function handleOpenNew(node: TreeNode): void {
  void openInNewWindow(node);
}

async function openWorkspaceInNewWindow(id: string): Promise<void> {
  workspaceMenuOpen.value = false;
  const entry = workspaces.value.find((item) => item.id === id);
  if (!entry) return;
  const args: JsonValue =
    entry.kind === "notes" ? { workspace: NOTES_WORKSPACE_ID } : { folder: entry.displayPath };
  try {
    await sol.window.create({ args }, callOptions());
  } catch (cause) {
    await notify(`新窗口打开失败：${messageOf(cause)}`, "error");
  }
}

function onWorkspacePick(id: string, event: MouseEvent): void {
  if (event.ctrlKey || event.metaKey) {
    void openWorkspaceInNewWindow(id);
    return;
  }
  void switchWorkspace(id);
}

async function openFolderWorkspaceByPath(displayPath: string): Promise<WorkspaceEntry | null> {
  let entry = workspaces.value.find(
    (workspace) => workspace.kind === "folder" && workspace.displayPath === displayPath,
  );
  if (!entry) {
    const created: WorkspaceEntry = {
      id: displayPath,
      kind: "folder",
      name: displayPath.split(/[\\/]/).filter(Boolean).pop() || displayPath,
      displayPath,
      token: "",
      nodes: [],
      loading: false,
      error: "",
      needsGrant: false,
    };
    await restoreFolderGrant(created);
    if (!created.token) {
      await notify(`文件夹「${created.name}」需要重新授权后才能打开`, "info");
      return null;
    }
    workspaces.value = [...workspaces.value, created];
    entry = created;
  } else if (!entry.token && !(await restoreFolderGrant(entry))) {
    await notify(`文件夹「${entry.name}」需要重新授权后才能打开`, "info");
    return null;
  }
  activeWorkspaceId.value = entry.id;
  if (!entry.nodes.length && !entry.loading) await loadFolderWorkspace(entry);
  return entry;
}

async function openFolderFileByPath(displayPath: string, relativePath: string): Promise<void> {
  const entry = await openFolderWorkspaceByPath(displayPath);
  if (!entry) return;
  selectedFolder.value = parentOf(relativePath);
  const name = relativePath.split("/").pop() || relativePath;
  await openTab(
    {
      id: `folder:${entry.id}:${relativePath}`,
      name,
      pathLabel: joinDisplayPath(entry.displayPath, relativePath, separatorOf(entry)),
      source: {
        kind: "folder",
        workspaceId: entry.id,
        token: entry.token,
        relativePath,
      },
    },
    false,
  );
}

async function openNoteByPath(relative: string): Promise<void> {
  const node = findNode(activeWorkspace.value?.nodes ?? [], relative);
  if (!node || node.kind !== "file") {
    await notify(`未找到笔记「${relative}」`, "info");
    return;
  }
  await openNode(node, false);
}

async function openExternalFile(item: PathItem): Promise<void> {
  await openTab(
    {
      id: `file:${item.displayPath}`,
      name: item.name || item.displayPath.split(/[\\/]/).pop() || item.displayPath,
      pathLabel: item.displayPath,
      source: { kind: "file", token: item.pathToken, relativePath: "" },
    },
    false,
  );
}

async function pickFiles(): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  try {
    const items = await sol.files.select(
      { mode: "file", multiple: true, access: "read-write" },
      callOptions(),
    );
    for (const item of items) await openExternalFile(item);
  } catch (cause) {
    await notify(`打开文件失败：${messageOf(cause)}`, "error");
  } finally {
    busy.value = false;
  }
}

async function readSource(source: TabSource): Promise<string> {
  if (source.kind === "scratch") return "";
  if (source.kind === "note") {
    const text = await sol.storage.fileRead(source.key, callOptions());
    if (text === null) throw new Error("笔记不存在或已被删除");
    return text;
  }
  return sol.files.readText(source.token, source.relativePath, callOptions());
}

async function writeSource(source: TabSource, text: string): Promise<void> {
  if (source.kind === "scratch") return;
  if (source.kind === "note") {
    await sol.storage.fileWrite(source.key, text, callOptions());
    return;
  }
  await sol.files.writeText(source.token, source.relativePath, text, true, callOptions());
}

function createScratchNote(initialContent = ""): void {
  const name = nextAvailableName("临时笔记", (candidate) =>
    tabs.value.some((tab) => tab.source.kind === "scratch" && tab.name === candidate),
  );
  const id = `scratch:${++scratchSeq}`;
  const tab: OpenTab = {
    id,
    name,
    pathLabel: name,
    source: { kind: "scratch" },
    content: initialContent,
    savedContent: "",
    status: "idle",
    error: "",
    savedAt: null,
    caret: 0,
    scrollTop: 0,
    pageScroll: 0,
    preview: false,
  };
  tabs.value = [...tabs.value, tab];
  activate(tab.id);
  persistScratchTabsNow();
}

async function buildTab(seed: TabSeed, preview: boolean): Promise<OpenTab | null> {
  try {
    const content = await readSource(seed.source);
    return {
      ...seed,
      content,
      savedContent: content,
      status: "saved",
      error: "",
      savedAt: null,
      caret: 0,
      scrollTop: 0,
      pageScroll: 0,
      preview,
    };
  } catch (cause) {
    await notify(`打开「${seed.name}」失败：${messageOf(cause)}`, "error");
    return null;
  }
}

async function openTab(seed: TabSeed, preview: boolean): Promise<void> {
  const existing = tabs.value.find((tab) => tab.id === seed.id);
  if (existing) {
    if (!preview) existing.preview = false;
    activate(existing.id);
    return;
  }
  if (preview) {
    const index = tabs.value.findIndex((tab) => tab.preview);
    if (index >= 0) {
      const tab = await buildTab(seed, true);
      if (!tab) return;
      const next = [...tabs.value];
      next[index] = tab;
      tabs.value = next;
      activate(tab.id);
      return;
    }
  }
  const tab = await buildTab(seed, preview);
  if (!tab) return;
  tabs.value = [...tabs.value, tab];
  activate(tab.id);
  persistScratchTabsNow();
}

function promoteTab(tab: OpenTab): void {
  if (tab.preview) tab.preview = false;
}

function pinTab(id: string): void {
  const tab = tabs.value.find((item) => item.id === id);
  if (tab) tab.preview = false;
}

function reorderTabs(from: number, to: number): void {
  if (from === to || from < 0 || to < 0) return;
  const next = [...tabs.value];
  const [moved] = next.splice(from, 1);
  if (!moved) return;
  next.splice(to, 0, moved);
  tabs.value = next;
}

function docViewport(): HTMLElement | null {
  const root = docScrollRef.value?.$el as HTMLElement | undefined;
  return root?.querySelector<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? null;
}

function rememberPosition(): void {
  const tab = activeTab.value;
  if (!tab) return;
  if (viewMode.value === "source") {
    const element = sourceRef.value;
    if (!element) return;
    tab.caret = element.selectionStart;
    tab.scrollTop = element.scrollTop;
    return;
  }
  const viewport = docViewport();
  if (viewport) tab.pageScroll = viewport.scrollTop;
}

function restorePosition(): void {
  const tab = activeTab.value;
  if (!tab) return;
  if (viewMode.value === "source") {
    const element = sourceRef.value;
    if (!element) return;
    const position = Math.min(tab.caret, element.value.length);
    element.setSelectionRange(position, position);
    element.scrollTop = tab.scrollTop;
    updateCursor();
    element.focus({ preventScroll: true });
    return;
  }
  const viewport = docViewport();
  if (viewport) viewport.scrollTop = tab.pageScroll;
}

function focusEditor(): void {
  if (viewMode.value === "source") {
    sourceRef.value?.focus({ preventScroll: true });
    return;
  }
  if (viewMode.value === "typora") {
    editorRef.value?.focus();
  }
}

function activate(id: string): void {
  if (activeId.value === id) return;
  const previous = activeTab.value;
  editorRef.value?.flush();
  rememberPosition();
  if (previous && autoSave.value && previous.content !== previous.savedContent) {
    clearTimer(previous.id);
    void saveTab(previous, true);
  }
  activeId.value = id;
  void nextTick(() => {
    restorePosition();
    focusEditor();
  });
}

function rememberDocScroll(): void {
  const tab = activeTab.value;
  const viewport = docViewport();
  if (tab && viewport) tab.pageScroll = viewport.scrollTop;
}

function updateCursor(): void {
  const element = sourceRef.value;
  const tab = activeTab.value;
  if (!element || !tab) return;
  cursor.value = offsetToPosition(element.value, element.selectionStart);
  tab.caret = element.selectionStart;
}

function setMode(mode: ViewMode): void {
  if (viewMode.value === mode) return;
  rememberPosition();
  editorRef.value?.flush();
  viewMode.value = mode;
  void nextTick(() => {
    restorePosition();
    focusEditor();
  });
}

function cycleMode(): void {
  const index = viewModes.findIndex((item) => item.value === viewMode.value);
  setMode(viewModes[(index + 1) % viewModes.length]!.value);
}

function onSourceInput(event: Event): void {
  const tab = activeTab.value;
  if (!tab) return;
  tab.content = (event.target as HTMLTextAreaElement).value;
  tab.status = "idle";
  promoteTab(tab);
  updateCursor();
  scheduleSave(tab);
}

function onSourceKeydown(event: KeyboardEvent): void {
  if (event.isComposing) return;
  const element = sourceRef.value;
  const tab = activeTab.value;
  if (!element || !tab) return;

  if (event.key === "Tab") {
    event.preventDefault();
    const res = indentCodeSelection(
      element.value,
      element.selectionStart,
      element.selectionEnd,
      event.shiftKey,
    );
    element.value = res.text;
    element.setSelectionRange(res.from, res.to);
    tab.content = res.text;
    tab.status = "idle";
    promoteTab(tab);
    updateCursor();
    scheduleSave(tab);
    return;
  }

  if (event.key === "Enter" && !event.ctrlKey && !event.metaKey && !event.altKey) {
    const start = element.selectionStart;
    const end = element.selectionEnd;
    const indent = computeAutoIndent(element.value.slice(0, start));
    if (!indent) return;
    event.preventDefault();
    const nextValue = `${element.value.slice(0, start)}\n${indent}${element.value.slice(end)}`;
    const nextCaret = start + 1 + indent.length;
    element.value = nextValue;
    element.setSelectionRange(nextCaret, nextCaret);
    tab.content = nextValue;
    tab.status = "idle";
    promoteTab(tab);
    updateCursor();
    scheduleSave(tab);
  }
}

function onSourcePaste(event: ClipboardEvent): void {
  const element = sourceRef.value;
  const tab = activeTab.value;
  if (!element || !tab || !event.clipboardData) return;
  const { files, htmlDataUrls } = extractImagesFromTransfer(event.clipboardData);
  if (!files.length && !htmlDataUrls.length) return;
  const plain = event.clipboardData.getData("text/plain").trim();
  if (!files.length && plain.length > 0) return;

  event.preventDefault();
  const start = element.selectionStart;
  const end = element.selectionEnd;
  void (async () => {
    const snippets: string[] = [];
    for (const file of files) {
      try {
        const res = await storeImageBlob(file);
        snippets.push(`![](${res.src})`);
      } catch {
        // 单张失败不阻断其余图片
      }
    }
    if (!snippets.length) {
      for (const dataUrl of htmlDataUrls) {
        try {
          const res = await storeImageDataUrl(dataUrl);
          if (res) snippets.push(`![](${res.src})`);
        } catch {
          // 忽略损坏的图片数据
        }
      }
    }
    if (!snippets.length || activeTab.value?.id !== tab.id) return;
    const insertText = snippets.join("\n\n");
    const nextValue = `${tab.content.slice(0, start)}${insertText}${tab.content.slice(end)}`;
    tab.content = nextValue;
    tab.status = "idle";
    promoteTab(tab);
    scheduleSave(tab);
    await nextTick();
    if (sourceRef.value) {
      const nextCaret = start + insertText.length;
      sourceRef.value.setSelectionRange(nextCaret, nextCaret);
      updateCursor();
    }
  })();
}

/** 单文档编辑器回写：整篇 Markdown 直接替换内容并进入自动保存。 */
function updateLive(markdown: string): void {
  const tab = activeTab.value;
  if (!tab) return;
  tab.content = markdown;
  tab.status = "idle";
  promoteTab(tab);
  scheduleSave(tab);
}

function transformBlock(kind: BlockKindTarget): void {
  editorRef.value?.transform(kind);
}

async function onLiveLink(href: string): Promise<void> {
  await handleLink(href);
}

function clearTimer(id: string): void {
  const timer = saveTimers.get(id);
  if (!timer) return;
  clearTimeout(timer);
  saveTimers.delete(id);
}

function scheduleSave(tab: OpenTab): void {
  if (tab.source.kind === "scratch") {
    schedulePersistScratchTabs();
    return;
  }
  if (!autoSave.value) return;
  const existing = saveTimers.get(tab.id);
  if (existing) clearTimeout(existing);
  saveTimers.set(
    tab.id,
    setTimeout(() => {
      saveTimers.delete(tab.id);
      void saveTab(tab, true);
    }, AUTO_SAVE_DELAY),
  );
}

async function saveTab(tab: OpenTab, silent: boolean): Promise<void> {
  if (tab.source.kind === "scratch") return;
  if (tab.status === "saving") return;
  const pending = tab.content;
  if (pending === tab.savedContent) return;
  tab.status = "saving";
  tab.error = "";
  try {
    await writeSource(tab.source, pending);
    tab.savedContent = pending;
    tab.savedAt = Date.now();
    tab.status = tab.content === pending ? "saved" : "idle";
    if (tab.content !== pending) scheduleSave(tab);
  } catch (cause) {
    tab.status = "error";
    tab.error = messageOf(cause);
    if (!silent) await notify(`保存「${tab.name}」失败：${tab.error}`, "error");
  }
}

async function saveActive(): Promise<void> {
  const tab = activeTab.value;
  if (!tab) return;
  editorRef.value?.flush();
  if (tab.source.kind === "scratch") {
    openSaveScratchDialog(tab);
    return;
  }
  clearTimer(tab.id);
  await saveTab(tab, false);
}

async function saveTabAs(tab: OpenTab | null = activeTab.value): Promise<boolean> {
  if (!tab) return false;
  editorRef.value?.flush();
  clearTimer(tab.id);
  try {
    const rawName = tab.name.trim() || "未命名";
    const suggestedName = /\.(md|markdown|mdx|txt)$/i.test(rawName) ? rawName : `${rawName}.md`;
    const target = await sol.files.selectSave({ suggestedName }, callOptions());
    if (!target) return false;
    await sol.files.writeText(target.pathToken, "", tab.content, true, callOptions());
    const wasActive = activeId.value === tab.id;
    tab.id = `file:${target.displayPath}`;
    tab.name = target.name || target.displayPath.split(/[\\/]/).pop() || target.displayPath;
    tab.pathLabel = target.displayPath;
    tab.source = { kind: "file", token: target.pathToken, relativePath: "" };
    tab.savedContent = tab.content;
    tab.savedAt = Date.now();
    tab.status = "saved";
    tab.error = "";
    tab.preview = false;
    if (wasActive) activeId.value = tab.id;
    persistScratchTabsNow();
    await notify(`已保存到 ${tab.name}`, "success");
    return true;
  } catch (cause) {
    await notify(`另存为失败：${messageOf(cause)}`, "error");
    return false;
  }
}

async function saveScratchToDisk(): Promise<void> {
  const tabId = dialog.value?.tabId;
  const tab = tabId ? tabs.value.find((item) => item.id === tabId) : activeTab.value;
  closeDialog();
  if (tab) await saveTabAs(tab);
}

async function closeTab(id: string): Promise<void> {
  editorRef.value?.flush();
  const index = tabs.value.findIndex((tab) => tab.id === id);
  if (index < 0) return;
  const tab = tabs.value[index]!;
  clearTimer(id);
  if (autoSave.value && tab.content !== tab.savedContent) await saveTab(tab, true);
  if (tab.content !== tab.savedContent) {
    const discard = await sol.ui
      .confirm({
        title: "还有未保存的修改",
        message: `「${tab.name}」的修改尚未写入磁盘，关闭标签后会丢失。`,
        confirmLabel: "放弃修改",
        cancelLabel: "继续编辑",
      })
      .catch(() => false);
    if (!discard) return;
  }
  const remaining = tabs.value.filter((item) => item.id !== id);
  tabs.value = remaining;
  if (tab.source.kind === "scratch") persistScratchTabsNow();
  if (activeId.value === id) {
    const next = remaining[Math.min(index, remaining.length - 1)];
    activeId.value = next?.id ?? "";
    void nextTick(() => {
      restorePosition();
      focusEditor();
    });
  }
}

async function closeExcept(keep: Set<string>): Promise<void> {
  editorRef.value?.flush();
  const targets = tabs.value.filter((tab) => !keep.has(tab.id));
  if (!targets.length) return;
  if (autoSave.value) {
    for (const tab of targets) {
      clearTimer(tab.id);
      await saveTab(tab, true);
    }
  }
  const dirty = targets.filter((tab) => tab.content !== tab.savedContent);
  if (dirty.length) {
    const discard = await sol.ui
      .confirm({
        title: "还有未保存的修改",
        message: `${dirty.length} 个标签的修改尚未写入磁盘，关闭后会丢失。`,
        confirmLabel: "放弃修改",
        cancelLabel: "取消",
      })
      .catch(() => false);
    if (!discard) return;
  }
  const removed = new Set(targets.map((tab) => tab.id));
  tabs.value = tabs.value.filter((tab) => !removed.has(tab.id));
  if (targets.some((tab) => tab.source.kind === "scratch")) persistScratchTabsNow();
  if (!tabs.value.some((tab) => tab.id === activeId.value)) {
    activeId.value = tabs.value[0]?.id ?? "";
    void nextTick(() => {
      restorePosition();
      focusEditor();
    });
  }
}

function stepTab(delta: number): void {
  if (tabs.value.length < 2) return;
  const index = tabs.value.findIndex((tab) => tab.id === activeId.value);
  const next = tabs.value[(index + delta + tabs.value.length) % tabs.value.length];
  if (next) activate(next.id);
}

function switchWorkspaceByOffset(delta: number): void {
  const index = workspaces.value.findIndex((entry) => entry.id === activeWorkspaceId.value);
  const next =
    workspaces.value[(index + delta + workspaces.value.length) % workspaces.value.length];
  if (next) void switchWorkspace(next.id);
}

async function jumpToHeading(line: number): Promise<void> {
  const tab = activeTab.value;
  if (!tab) return;
  if (viewMode.value === "source") {
    const element = sourceRef.value;
    if (!element) return;
    const offset = lineStartOffset(tab.content, line);
    element.focus({ preventScroll: true });
    element.setSelectionRange(offset, offset);
    const lineHeight = Number.parseFloat(getComputedStyle(element).lineHeight) || 24;
    element.scrollTop = Math.max(0, line * lineHeight - element.clientHeight / 3);
    tab.caret = offset;
    tab.scrollTop = element.scrollTop;
    updateCursor();
    return;
  }
  await nextTick();
  let target = docContentRef.value?.querySelector<HTMLElement>(`[data-line="${line}"]`) ?? null;
  if (!target) {
    const index = outline.value.findIndex((item) => item.line === line);
    if (index >= 0) {
      const headings = docContentRef.value?.querySelectorAll<HTMLElement>("h1, h2, h3, h4, h5, h6");
      target = headings?.[index] ?? null;
    }
  }
  target?.scrollIntoView({ block: "start" });
}

async function scrollToAnchor(raw: string): Promise<void> {
  if (viewMode.value === "source") setMode("typora");
  await nextTick();
  let text = raw;
  try {
    text = decodeURIComponent(raw);
  } catch {
    // 保留原始文本继续匹配。
  }
  const headings = docContentRef.value?.querySelectorAll<HTMLElement>("h1, h2, h3, h4, h5, h6");
  const target = headings
    ? Array.from(headings).find((heading) => (heading.textContent ?? "").trim() === text)
    : undefined;
  if (!target) {
    await notify(`未找到标题「${text}」`, "info");
    return;
  }
  target.scrollIntoView({ block: "start" });
}

async function openNoteByRelativePath(basePath: string, href: string): Promise<boolean> {
  const target = resolveRelativePath(parentOf(basePath), href);
  if (!target) return false;
  const node = findNode(activeWorkspace.value?.nodes ?? [], target);
  if (!node || node.kind !== "file") return false;
  await openNode(node, false);
  return true;
}

/** 阅读模式与预览编辑共用同一套链接处理：外链、锚点、库内笔记跳转。 */
async function handleLink(href: string): Promise<void> {
  if (!href) return;
  if (/^https?:\/\//i.test(href)) {
    await sol.system.openUrl(href, callOptions()).catch(async (cause: unknown) => {
      await notify(`打开链接失败：${messageOf(cause)}`, "error");
    });
    return;
  }
  if (href.startsWith("#")) {
    await scrollToAnchor(href.slice(1));
    return;
  }
  const tab = activeTab.value;
  if (tab?.source.kind === "note") {
    const relative = tab.source.key.slice(NOTES_PREFIX.length);
    if (await openNoteByRelativePath(relative, href)) return;
  }
  if ((tab?.source.kind === "folder" || tab?.source.kind === "file") && tab.source.relativePath) {
    if (activeWorkspace.value?.kind === "folder") {
      const target = resolveRelativePath(parentOf(tab.source.relativePath), href);
      if (target && isDocumentFile(target)) {
        const node = findNode(activeWorkspace.value.nodes, target);
        if (node) {
          await openNode(node, false);
          return;
        }
      }
    }
  }
  await notify("只能打开 http(s) 链接或文件夹内的文档链接", "info");
}

function onDocBackgroundClick(event: MouseEvent): void {
  if (viewMode.value !== "typora") return;
  if (event.target === docContentRef.value) {
    editorRef.value?.focus(true);
  }
}

async function onPreviewClick(event: MouseEvent): Promise<void> {
  const target = event.target as HTMLElement | null;
  if (!target) return;

  const foldBtn = target.closest<HTMLElement>("[data-code-fold]");
  if (foldBtn) {
    const block = foldBtn.closest<HTMLElement>(".sol-code-block");
    if (block) {
      setReadingCodeBlockCollapsed(block, block.dataset.collapsed !== "true");
      syncReadingCodeBlockSummary();
    }
    return;
  }

  const copyBtn = target.closest<HTMLButtonElement>("[data-code-copy]");
  if (copyBtn) {
    const block = copyBtn.closest<HTMLElement>(".sol-code-block");
    const codeText = block?.querySelector<HTMLElement>("code")?.textContent ?? "";
    if (await copyText(codeText)) {
      const label = copyBtn.querySelector("span:last-child");
      copyBtn.classList.add("is-copied");
      if (label) label.textContent = "已复制";
      window.setTimeout(() => {
        copyBtn.classList.remove("is-copied");
        if (label) label.textContent = "复制";
      }, 1500);
    }
    return;
  }

  const header = target.closest<HTMLElement>(".sol-code-header");
  if (header) {
    const block = header.closest<HTMLElement>(".sol-code-block");
    if (block?.dataset.collapsed === "true") {
      setReadingCodeBlockCollapsed(block, false);
      syncReadingCodeBlockSummary();
    }
    return;
  }

  const anchor = target.closest("a");
  if (!anchor) return;
  const href = anchor.getAttribute("href") ?? "";
  if (!href) return;
  event.preventDefault();
  await handleLink(href);
}

async function copyText(value: string): Promise<boolean> {
  try {
    await sol.clipboard.writeText(value, callOptions());
    return true;
  } catch {
    return false;
  }
}

async function copyActivePath(): Promise<void> {
  const tab = activeTab.value;
  if (!tab) return;
  await copyNotice(tab.pathLabel);
}

async function revealWorkspace(): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder") return;
  try {
    await sol.files.reveal(workspace.token, callOptions());
  } catch (cause) {
    await notify(`无法定位文件：${messageOf(cause)}`, "error");
  }
}

/* ---------- 笔记库与对话框 ---------- */

function groupHint(target: string): string {
  return target ? `位置：我的笔记 / ${target.split("/").join(" / ")}` : "位置：我的笔记（根目录）";
}

function folderHint(target: string): string {
  const workspace = activeWorkspace.value;
  if (!workspace) return "";
  return target
    ? `位置：${workspace.name} / ${target.split("/").join(" / ")}`
    : `位置：${workspace.name}（根目录）`;
}

function openNoteDialog(target = selectedGroup.value): void {
  dialogError.value = "";
  dialog.value = { kind: "note", title: "新建笔记", hint: groupHint(target), value: "", target };
}

function openGroupDialog(target = selectedGroup.value): void {
  dialogError.value = "";
  dialog.value = { kind: "group", title: "新建分组", hint: groupHint(target), value: "", target };
}

function openFileDialog(target = selectedFolder.value): void {
  dialogError.value = "";
  dialog.value = { kind: "file", title: "新建文件", hint: folderHint(target), value: "", target };
}

function openFolderDialog(target = selectedFolder.value): void {
  dialogError.value = "";
  dialog.value = {
    kind: "folder",
    title: "新建文件夹",
    hint: folderHint(target),
    value: "",
    target,
  };
}

function openSaveScratchDialog(tab: OpenTab, target = selectedGroup.value): void {
  dialogError.value = "";
  dialog.value = {
    kind: "save-scratch",
    title: "保存临时笔记",
    hint: groupHint(target),
    value: tab.name,
    target,
    tabId: tab.id,
  };
}

function startInlineRename(node: TreeNode): void {
  renamingPath.value = node.path;
  renamingValue.value = node.name;
}

function cancelInlineRename(): void {
  if (renamingBusy.value) return;
  renamingPath.value = "";
  renamingValue.value = "";
}

async function commitInlineRename(node: TreeNode): Promise<void> {
  if (renamingPath.value !== node.path || renamingBusy.value) return;
  const raw = renamingValue.value;
  renamingPath.value = "";
  renamingValue.value = "";
  const workspace = activeWorkspace.value;
  if (!workspace) return;
  if (workspace.kind === "folder") {
    if (node.kind !== "file") return;
    const trimmed = raw.trim();
    if (!trimmed || trimmed === node.name) return;
    const error = validateFileName(trimmed);
    if (error) {
      await notify(error, "error");
      return;
    }
    await renameFolderFile(node, trimmed);
    return;
  }
  const name = normalizeNoteName(raw);
  if (!name || name === node.name) return;
  const error = validateEntryName(name);
  if (error) {
    await notify(error, "error");
    return;
  }
  if (node.kind === "file") {
    if (noteExists(parentOf(node.path), name, node.path)) {
      await notify("同一分组下已有同名笔记", "error");
      return;
    }
    await renameNote(node, name);
    return;
  }
  if (groupExists(parentOf(node.path), name, node.path)) {
    await notify("同一位置已有同名分组", "error");
    return;
  }
  await renameGroup(node, name);
}

function focusDialogInput(): void {
  void nextTick(() => {
    const element = document.querySelector<HTMLInputElement>(".sol-dialog-input");
    element?.focus();
    element?.select();
  });
}

function closeDialog(): void {
  if (dialogBusy.value) return;
  dialog.value = null;
  dialogError.value = "";
}

function noteExists(group: string, name: string, ignore?: string): boolean {
  const nodes =
    workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID)?.nodes ?? [];
  const path = `${group ? `${group}/` : ""}${name}.md`;
  if (ignore === path) return false;
  return Boolean(findNode(nodes, path));
}

function groupExists(parent: string, name: string, ignore?: string): boolean {
  const nodes =
    workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID)?.nodes ?? [];
  const path = `${parent ? `${parent}/` : ""}${name}`;
  if (ignore === path) return false;
  return Boolean(findNode(nodes, path));
}

async function submitDialog(): Promise<void> {
  const state = dialog.value;
  if (!state || dialogBusy.value) return;
  const raw = state.value;
  dialogError.value = "";
  if (state.kind === "file") {
    const error = validateFileName(raw);
    if (error) {
      dialogError.value = error;
      return;
    }
    await createFile(state.target, raw.trim());
    return;
  }
  if (state.kind === "folder") {
    const error = validateFileName(raw);
    if (error) {
      dialogError.value = error.replace(/文件/g, "文件夹");
      return;
    }
    await createFolder(state.target, raw.trim());
    return;
  }
  if (state.kind === "note" || state.kind === "group") {
    const typed = normalizeNoteName(raw);
    // 名称留空时用「新笔记 / 新分组」，重名则追加序号，避免阻塞创建流程。
    const name =
      typed ||
      nextAvailableName(state.kind === "note" ? "新笔记" : "新分组", (candidate) =>
        state.kind === "note"
          ? noteExists(state.target, candidate)
          : groupExists(state.target, candidate),
      );
    const error = validateEntryName(name);
    if (error) {
      dialogError.value = error;
      return;
    }
    if (state.kind === "note") {
      if (typed && noteExists(state.target, name)) {
        dialogError.value = "同一分组下已有同名笔记";
        return;
      }
      await createNote(state.target, name);
      return;
    }
    if (typed && groupExists(state.target, name)) {
      dialogError.value = "同一位置已有同名分组";
      return;
    }
    await createGroup(state.target, name);
    return;
  }
  if (state.kind === "save-scratch") {
    const typed = normalizeNoteName(raw);
    const name =
      typed || nextAvailableName("新笔记", (candidate) => noteExists(state.target, candidate));
    const error = validateEntryName(name);
    if (error) {
      dialogError.value = error;
      return;
    }
    if (typed && noteExists(state.target, name)) {
      dialogError.value = "同一分组下已有同名笔记";
      return;
    }
    if (state.tabId) await saveScratchAsNote(state.tabId, state.target, name);
  }
}

async function saveScratchAsNote(tabId: string, group: string, name: string): Promise<void> {
  const tab = tabs.value.find((item) => item.id === tabId);
  if (!tab) {
    dialog.value = null;
    return;
  }
  dialogBusy.value = true;
  try {
    const key = noteKey(group, name);
    const relative = key.slice(NOTES_PREFIX.length);
    const content = tab.content;
    await sol.storage.fileWrite(key, content, callOptions());
    const wasActive = activeId.value === tab.id;
    tab.id = `note:${key}`;
    tab.name = name;
    tab.pathLabel = `我的笔记/${relative.replace(/\.md$/i, "")}`;
    tab.source = { kind: "note", key };
    tab.savedContent = content;
    tab.savedAt = Date.now();
    tab.status = "saved";
    tab.error = "";
    if (wasActive) activeId.value = tab.id;
    dialog.value = null;
    persistScratchTabsNow();
    await loadLibrary();
  } catch (cause) {
    dialogError.value = `保存失败：${messageOf(cause)}`;
  } finally {
    dialogBusy.value = false;
  }
}

async function createNote(group: string, name: string): Promise<void> {
  dialogBusy.value = true;
  try {
    await sol.storage.fileWrite(noteKey(group, name), "", callOptions());
    dialog.value = null;
    await loadLibrary();
    const node = findNode(
      activeWorkspace.value?.nodes ?? [],
      `${group ? `${group}/` : ""}${name}.md`,
    );
    if (node) await openNode(node, false);
  } catch (cause) {
    dialogError.value = `创建失败：${messageOf(cause)}`;
  } finally {
    dialogBusy.value = false;
  }
}

async function createGroup(parent: string, name: string): Promise<void> {
  dialogBusy.value = true;
  try {
    const path = `${parent ? `${parent}/` : ""}${name}`;
    await sol.storage.fileWrite(groupMarkerKey(path), "", callOptions());
    dialog.value = null;
    const keep = expandedGroups(
      workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID)?.nodes ?? [],
    );
    keep.add(path);
    await loadLibrary(keep);
    selectedGroup.value = path;
    const node = findNode(activeWorkspace.value?.nodes ?? [], path);
    if (node?.kind === "directory") node.expanded = true;
  } catch (cause) {
    dialogError.value = `创建失败：${messageOf(cause)}`;
  } finally {
    dialogBusy.value = false;
  }
}

async function createFolder(target: string, name: string): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder") return;
  dialogBusy.value = true;
  try {
    const relative = joinRelativePath(target, name);
    await sol.files.mkdir(workspace.token, relative, callOptions());
    dialog.value = null;
    const node: TreeNode = {
      kind: "directory",
      name,
      path: relative,
      expanded: true,
      loading: false,
      error: "",
      children: [],
    };
    const parent = target ? findNode(workspace.nodes, target) : null;
    if (parent?.kind === "directory" && parent.children) {
      parent.expanded = true;
      parent.children = sortNodes([...parent.children, node]);
    } else {
      await loadFolderWorkspace(workspace);
      const created = findNode(workspace.nodes, relative);
      if (created?.kind === "directory") {
        created.expanded = true;
        created.children = [];
      }
    }
    selectedFolder.value = relative;
    await notify(`已创建文件夹「${name}」`, "success");
  } catch (cause) {
    dialogError.value = `创建失败：${messageOf(cause)}`;
  } finally {
    dialogBusy.value = false;
  }
}

async function createFile(target: string, name: string): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder") return;
  dialogBusy.value = true;
  try {
    const relative = joinRelativePath(target, name);
    await sol.files.writeText(workspace.token, relative, "", false, callOptions());
    dialog.value = null;
    const node: TreeNode = { kind: "file", name, path: relative };
    const parent = target ? findNode(workspace.nodes, target) : null;
    if (parent?.kind === "directory" && parent.children) {
      parent.expanded = true;
      parent.children = sortNodes([...parent.children, node]);
    } else {
      await loadFolderWorkspace(workspace);
    }
    await openNode(node, false);
  } catch (cause) {
    dialogError.value = `创建失败：${messageOf(cause)}`;
  } finally {
    dialogBusy.value = false;
  }
}

function retargetFolderTabs(
  workspace: WorkspaceEntry,
  oldRelative: string,
  newRelative: string,
  newName: string,
): void {
  const activeBefore = tabs.value.find((tab) => tab.id === activeId.value) ?? null;
  for (const tab of tabs.value) {
    if (
      tab.source.kind !== "folder" ||
      tab.source.workspaceId !== workspace.id ||
      tab.source.relativePath !== oldRelative
    ) {
      continue;
    }
    tab.source = { ...tab.source, relativePath: newRelative };
    tab.id = `folder:${tab.source.workspaceId}:${newRelative}`;
    tab.name = newName;
    tab.pathLabel = joinDisplayPath(workspace.displayPath, newRelative, separatorOf(workspace));
  }
  if (activeBefore) activeId.value = activeBefore.id;
}

function closeFolderTabs(workspaceId: string, relativePath: string): void {
  editorRef.value?.flush();
  const removed = tabs.value.filter(
    (tab) =>
      tab.source.kind === "folder" &&
      tab.source.workspaceId === workspaceId &&
      tab.source.relativePath === relativePath,
  );
  if (!removed.length) return;
  for (const tab of removed) clearTimer(tab.id);
  const ids = new Set(removed.map((tab) => tab.id));
  const firstIndex = tabs.value.findIndex((tab) => ids.has(tab.id));
  tabs.value = tabs.value.filter((tab) => !ids.has(tab.id));
  if (ids.has(activeId.value)) {
    const next = tabs.value[Math.min(firstIndex, tabs.value.length - 1)];
    activeId.value = next?.id ?? "";
    void nextTick(() => {
      restorePosition();
      focusEditor();
    });
  }
}

function updateFolderSiblings(
  workspace: WorkspaceEntry,
  parentPath: string,
  updater: (nodes: TreeNode[]) => TreeNode[],
): void {
  if (!parentPath) {
    workspace.nodes = sortNodes(updater(workspace.nodes));
    return;
  }
  const parent = findNode(workspace.nodes, parentPath);
  if (parent?.kind === "directory" && parent.children) {
    parent.children = sortNodes(updater(parent.children));
  }
}

async function renameFolderFile(node: TreeNode, name: string): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder" || node.kind !== "file") return;
  const oldRelative = node.path;
  const parentPath = parentOf(oldRelative);
  const newRelative = joinRelativePath(parentPath, name);
  if (oldRelative === newRelative) return;
  renamingBusy.value = true;
  try {
    editorRef.value?.flush();
    const open = tabs.value.find(
      (tab) =>
        tab.source.kind === "folder" &&
        tab.source.workspaceId === workspace.id &&
        tab.source.relativePath === oldRelative,
    );
    const content = open
      ? open.content
      : await sol.files.readText(workspace.token, oldRelative, callOptions());
    await sol.files.writeText(workspace.token, newRelative, content, false, callOptions());
    await sol.files.remove(workspace.token, oldRelative, callOptions());
    if (open) {
      open.savedContent = content;
      open.status = "saved";
    }
    retargetFolderTabs(workspace, oldRelative, newRelative, name);
    updateFolderSiblings(workspace, parentPath, (siblings) =>
      siblings.map((item) =>
        item.kind === "file" && item.path === oldRelative
          ? { ...item, name, path: newRelative }
          : item,
      ),
    );
  } catch (cause) {
    await notify(`重命名失败：${messageOf(cause)}`, "error");
  } finally {
    renamingBusy.value = false;
  }
}

async function deleteFolderFile(node: TreeNode, permanent = false): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder" || node.kind !== "file") return;
  const discard = await sol.ui
    .confirm({
      title: permanent ? "永久删除文件" : "移入回收站",
      message: permanent
        ? `确定永久删除「${node.name}」吗？删除后无法恢复，未保存的修改也会丢失。`
        : `确定将「${node.name}」移入回收站吗？`,
      confirmLabel: permanent ? "永久删除" : "移入回收站",
      cancelLabel: "取消",
      tone: "destructive",
    })
    .catch(() => false);
  if (!discard) return;
  try {
    closeFolderTabs(workspace.id, node.path);
    if (permanent) await sol.files.remove(workspace.token, node.path, callOptions());
    else await sol.files.trash(workspace.token, node.path, callOptions());
    updateFolderSiblings(workspace, parentOf(node.path), (siblings) =>
      siblings.filter((item) => item.path !== node.path),
    );
    await notify(
      permanent ? `已永久删除「${node.name}」` : `已移入回收站「${node.name}」`,
      "success",
    );
  } catch (cause) {
    await notify(`删除失败：${messageOf(cause)}`, "error");
  }
}

async function deleteFolderDirectory(node: TreeNode, permanent = false): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder" || node.kind !== "directory") return;
  const discard = await sol.ui
    .confirm({
      title: permanent ? "永久删除文件夹" : "移入回收站",
      message: permanent
        ? `确定永久删除文件夹「${node.name}」及其全部内容吗？删除后无法恢复。`
        : `确定将文件夹「${node.name}」及其内容移入回收站吗？`,
      confirmLabel: permanent ? "永久删除" : "移入回收站",
      cancelLabel: "取消",
      tone: "destructive",
    })
    .catch(() => false);
  if (!discard) return;
  try {
    const prefix = `${node.path}/`;
    const affected = tabs.value.filter(
      (tab) =>
        tab.source.kind === "folder" &&
        tab.source.workspaceId === workspace.id &&
        (tab.source.relativePath === node.path || tab.source.relativePath.startsWith(prefix)),
    );
    for (const tab of affected)
      closeFolderTabs(workspace.id, (tab.source as { relativePath: string }).relativePath);
    if (permanent) await sol.files.remove(workspace.token, node.path, callOptions());
    else await sol.files.trash(workspace.token, node.path, callOptions());
    updateFolderSiblings(workspace, parentOf(node.path), (siblings) =>
      siblings.filter((item) => item.path !== node.path),
    );
    if (selectedFolder.value === node.path || selectedFolder.value.startsWith(prefix)) {
      selectedFolder.value = parentOf(node.path);
    }
    await notify(
      permanent ? `已永久删除「${node.name}」` : `已移入回收站「${node.name}」`,
      "success",
    );
  } catch (cause) {
    await notify(`删除失败：${messageOf(cause)}`, "error");
  }
}

function collapseAllNodes(nodes: TreeNode[]): void {
  for (const node of nodes) {
    if (node.kind === "directory") {
      node.expanded = false;
      if (node.children) collapseAllNodes(node.children);
    }
  }
}

async function duplicateNote(node: TreeNode): Promise<void> {
  if (node.kind !== "file") return;
  const group = parentOf(node.path);
  const baseName = node.name.replace(/\.md$/i, "");
  const copyName = nextAvailableName(`${baseName} 副本`, (candidate) =>
    noteExists(group, candidate),
  );
  try {
    const text = (await sol.storage.fileRead(`${NOTES_PREFIX}${node.path}`, callOptions())) ?? "";
    const nextKey = noteKey(group, copyName);
    await sol.storage.fileWrite(nextKey, text, callOptions());
    await loadLibrary();
    const created = findNode(
      activeWorkspace.value?.nodes ?? [],
      `${group ? `${group}/` : ""}${copyName}.md`,
    );
    if (created) await openNode(created, false);
    await notify(`已创建副本「${copyName}」`, "success");
  } catch (cause) {
    await notify(`创建副本失败：${messageOf(cause)}`, "error");
  }
}

async function duplicateFolderFile(node: TreeNode): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || workspace.kind !== "folder" || node.kind !== "file") return;
  const parentPath = parentOf(node.path);
  const dot = node.name.lastIndexOf(".");
  const stem = dot > 0 ? node.name.slice(0, dot) : node.name;
  const ext = dot > 0 ? node.name.slice(dot) : "";
  const copyName = nextAvailableName(`${stem}-copy`, (candidate) =>
    Boolean(findNode(workspace.nodes, joinRelativePath(parentPath, `${candidate}${ext}`))),
  );
  const fullName = `${copyName}${ext}`;
  const destPath = joinRelativePath(parentPath, fullName);
  try {
    const content = await sol.files.readText(workspace.token, node.path, callOptions());
    await sol.files.writeText(workspace.token, destPath, content, false, callOptions());
    const created: TreeNode = { kind: "file", name: fullName, path: destPath };
    updateFolderSiblings(workspace, parentPath, (siblings) => sortNodes([...siblings, created]));
    await openNode(created, false);
    await notify(`已创建副本「${fullName}」`, "success");
  } catch (cause) {
    await notify(`创建副本失败：${messageOf(cause)}`, "error");
  }
}

async function saveNodeAsLocal(node: TreeNode): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace || node.kind !== "file") return;
  try {
    const content =
      workspace.kind === "notes"
        ? ((await sol.storage.fileRead(`${NOTES_PREFIX}${node.path}`, callOptions())) ?? "")
        : await sol.files.readText(workspace.token, node.path, callOptions());
    const rawName = node.name.trim() || "未命名";
    const suggestedName = /\.(md|markdown|mdx|txt)$/i.test(rawName) ? rawName : `${rawName}.md`;
    const target = await sol.files.selectSave({ suggestedName }, callOptions());
    if (!target) return;
    await sol.files.writeText(target.pathToken, "", content, true, callOptions());
    await notify(`已另存为 ${target.name || target.displayPath}`, "success");
  } catch (cause) {
    await notify(`另存为失败：${messageOf(cause)}`, "error");
  }
}

function openSidebarEmptyMenu(event: MouseEvent): void {
  if (!activeWorkspace.value) return;
  workspaceMenuOpen.value = false;
  tabMenu.value = null;
  blockMenu.value = null;
  treeMenu.value = {
    x: Math.max(8, Math.min(event.clientX, window.innerWidth - 200)),
    y: Math.max(8, Math.min(event.clientY, window.innerHeight - 200)),
    node: null,
  };
}

/** 笔记键变更后同步已打开标签的 id、标题与路径，避免出现指向旧键的死标签。 */
function retargetNoteTabs(oldPath: string, newPath: string): void {
  const activeBefore = tabs.value.find((tab) => tab.id === activeId.value) ?? null;
  for (const tab of tabs.value) {
    if (tab.source.kind !== "note") continue;
    const relative = tab.source.key.slice(NOTES_PREFIX.length);
    const next =
      relative === oldPath
        ? newPath
        : isWithin(relative, oldPath)
          ? `${newPath}${relative.slice(oldPath.length)}`
          : relative;
    if (next === relative) continue;
    const key = `${NOTES_PREFIX}${next}`;
    tab.source = { kind: "note", key };
    tab.id = `note:${key}`;
    tab.name = next.split("/").pop()?.replace(/\.md$/i, "") ?? tab.name;
    tab.pathLabel = `我的笔记/${next.replace(/\.md$/i, "")}`;
  }
  if (activeBefore) activeId.value = activeBefore.id;
}

async function renameNote(node: TreeNode, name: string): Promise<void> {
  renamingBusy.value = true;
  try {
    const oldRelative = node.path;
    const parent = parentOf(oldRelative);
    const newRelative = `${parent ? `${parent}/` : ""}${name}.md`;
    if (oldRelative === newRelative) return;
    const text = await sol.storage.fileRead(`${NOTES_PREFIX}${oldRelative}`, callOptions());
    if (text === null) {
      throw new Error("源笔记不存在，操作已中止");
    }
    await sol.storage.fileWrite(`${NOTES_PREFIX}${newRelative}`, text, callOptions());
    await sol.storage.fileRemove(`${NOTES_PREFIX}${oldRelative}`, callOptions());
    retargetNoteTabs(oldRelative, newRelative);
    await loadLibrary();
  } catch (cause) {
    await notify(`重命名失败：${messageOf(cause)}`, "error");
  } finally {
    renamingBusy.value = false;
  }
}

async function renameGroup(node: TreeNode, name: string): Promise<void> {
  renamingBusy.value = true;
  try {
    const oldPath = node.path;
    const parent = parentOf(oldPath);
    const newPath = `${parent ? `${parent}/` : ""}${name}`;
    if (oldPath === newPath) return;
    const keys = await sol.storage.fileList(`${NOTES_PREFIX}${oldPath}/`, callOptions());
    for (const key of keys) {
      const relative = key.slice(NOTES_PREFIX.length);
      const next = replaceGroupPrefix(relative, oldPath, newPath);
      const text = await sol.storage.fileRead(key, callOptions());
      if (text === null) {
        throw new Error(`源笔记「${relative}」不存在，操作已中止`);
      }
      await sol.storage.fileWrite(`${NOTES_PREFIX}${next}`, text, callOptions());
      await sol.storage.fileRemove(key, callOptions());
    }
    retargetNoteTabs(oldPath, newPath);
    const keep = new Set<string>();
    for (const path of expandedGroups(
      workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID)?.nodes ?? [],
    )) {
      keep.add(replaceGroupPrefix(path, oldPath, newPath));
    }
    keep.add(newPath);
    if (insideGroup(selectedGroup.value, oldPath)) {
      selectedGroup.value = replaceGroupPrefix(selectedGroup.value, oldPath, newPath);
    }
    await loadLibrary(keep);
  } catch (cause) {
    await notify(`重命名失败：${messageOf(cause)}`, "error");
  } finally {
    renamingBusy.value = false;
  }
}

function closeTabsByKeys(keys: Set<string>): void {
  editorRef.value?.flush();
  const removed = tabs.value.filter(
    (tab) => tab.source.kind === "note" && keys.has(tab.source.key),
  );
  if (!removed.length) return;
  const ids = new Set(removed.map((tab) => tab.id));
  const firstIndex = tabs.value.findIndex((tab) => ids.has(tab.id));
  tabs.value = tabs.value.filter((tab) => !ids.has(tab.id));
  if (ids.has(activeId.value)) {
    const next = tabs.value[Math.min(firstIndex, tabs.value.length - 1)];
    activeId.value = next?.id ?? "";
    void nextTick(() => {
      restorePosition();
      focusEditor();
    });
  }
}

async function deleteNote(node: TreeNode): Promise<void> {
  const key = `${NOTES_PREFIX}${node.path}`;
  const discard = await sol.ui
    .confirm({
      title: "删除笔记",
      message: `确定删除「${node.name}」吗？删除后无法恢复，未保存的修改也会丢失。`,
      confirmLabel: "删除",
      cancelLabel: "取消",
    })
    .catch(() => false);
  if (!discard) return;
  try {
    closeTabsByKeys(new Set([key]));
    await sol.storage.fileRemove(key, callOptions());
    await loadLibrary();
  } catch (cause) {
    await notify(`删除失败：${messageOf(cause)}`, "error");
  }
}

async function deleteGroup(node: TreeNode): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace) return;
  const notes = countNotes(workspace.nodes, node.path);
  const discard = await sol.ui
    .confirm({
      title: "删除分组",
      message: `确定删除分组「${node.name}」${notes ? `及其中的 ${notes} 篇笔记` : ""}吗？删除后无法恢复，未保存的修改也会丢失。`,
      confirmLabel: "删除",
      cancelLabel: "取消",
    })
    .catch(() => false);
  if (!discard) return;
  try {
    const keys = await sol.storage.fileList(`${NOTES_PREFIX}${node.path}/`, callOptions());
    closeTabsByKeys(new Set(keys));
    for (const key of keys) await sol.storage.fileRemove(key, callOptions());
    await loadLibrary();
    if (insideGroup(selectedGroup.value, node.path)) selectedGroup.value = parentOf(node.path);
  } catch (cause) {
    await notify(`删除失败：${messageOf(cause)}`, "error");
  }
}

function dragTargetOf(node: TreeNode): string {
  return node.kind === "directory" ? node.path : parentOf(node.path);
}

type DropHit = { target: string; valid: boolean };

/** 指针位置命中哪个分组：目录行是自身，文件行是其所在分组，底部区域是根目录。 */
function hitTestDrop(clientX: number, clientY: number): DropHit | null {
  const dragged = draggingNode.value;
  if (!dragged) return null;
  const element = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
  if (!element) return null;
  if (element.closest(".sol-drop-root")) return { target: "", valid: true };
  const row = element.closest<HTMLElement>(".sol-tree-row[data-node-path]");
  if (!row) return null;
  const node = findNode(activeWorkspace.value?.nodes ?? [], row.dataset.nodePath ?? "");
  if (!node) return null;
  const target = node.kind === "directory" ? node.path : parentOf(node.path);
  const blocked =
    (dragged.kind === "directory" && isWithin(target, dragged.path)) ||
    reparentPath(dragged.path, target) === dragged.path;
  return { target, valid: !blocked };
}

function updateDropTarget(clientX: number, clientY: number): void {
  const hit = hitTestDrop(clientX, clientY);
  dropValid.value = hit?.valid ?? false;
  dropTargetPath.value = hit?.valid ? hit.target : "";
}

/** 拖拽结束后紧跟的 click 会把文件打开，需要吞掉这一次。 */
function suppressNextClick(): void {
  const stop = (event: MouseEvent): void => {
    event.stopPropagation();
    event.preventDefault();
    window.removeEventListener("click", stop, true);
  };
  window.addEventListener("click", stop, true);
  window.setTimeout(() => window.removeEventListener("click", stop, true), 300);
}

/**
 * 用指针事件实现拖拽而不是 HTML5 DnD：
 * Tauri 的 WebView2 会接管原生拖放，页面里的 dragstart/drop 在实机上不会触发。
 */
function beginPointerDrag(node: TreeNode, event: PointerEvent): void {
  if (
    !canDragNodes.value ||
    renamingPath.value ||
    event.button !== 0 ||
    event.ctrlKey ||
    event.metaKey
  ) {
    return;
  }
  if (!isLibrary.value && node.kind !== "file") return;
  const origin = { x: event.clientX, y: event.clientY };
  let started = false;

  const move = (next: PointerEvent): void => {
    if (!started && Math.hypot(next.clientX - origin.x, next.clientY - origin.y) < 5) return;
    if (!started) {
      started = true;
      draggingNode.value = node;
      dragPoint.value = { x: next.clientX, y: next.clientY };
      document.body.classList.add("sol-is-dragging");
    }
    dragPoint.value = { x: next.clientX, y: next.clientY };
    updateDropTarget(next.clientX, next.clientY);
  };

  const finish = (next: PointerEvent): void => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", finish);
    document.body.classList.remove("sol-is-dragging");
    if (!started) return;
    const hit = hitTestDrop(next.clientX, next.clientY);
    draggingNode.value = null;
    dragPoint.value = null;
    dropTargetPath.value = "";
    dropValid.value = false;
    suppressNextClick();
    if (hit?.valid) void moveEntry(node, hit.target);
  };

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", finish);
}

async function moveEntry(node: TreeNode, target: string): Promise<void> {
  const workspace = activeWorkspace.value;
  if (!workspace) return;
  if (workspace.kind === "folder") {
    if (node.kind !== "file") return;
    const oldPath = node.path;
    const destination = reparentPath(oldPath, target);
    if (destination === oldPath) return;
    const clash = findNode(workspace.nodes, destination);
    if (clash) {
      await notify(`目标位置已有同名${clash.kind === "file" ? "文件" : "目录"}`, "error");
      return;
    }
    try {
      editorRef.value?.flush();
      const open = tabs.value.find(
        (tab) =>
          tab.source.kind === "folder" &&
          tab.source.workspaceId === workspace.id &&
          tab.source.relativePath === oldPath,
      );
      const content = open
        ? open.content
        : await sol.files.readText(workspace.token, oldPath, callOptions());
      await sol.files.writeText(workspace.token, destination, content, false, callOptions());
      await sol.files.remove(workspace.token, oldPath, callOptions());
      if (open) {
        open.savedContent = content;
        open.status = "saved";
      }
      retargetFolderTabs(workspace, oldPath, destination, node.name);
      updateFolderSiblings(workspace, parentOf(oldPath), (siblings) =>
        siblings.filter((item) => item.path !== oldPath),
      );
      const moved: TreeNode = { ...node, path: destination };
      if (!target) {
        workspace.nodes = sortNodes([...workspace.nodes, moved]);
      } else {
        const destDir = findNode(workspace.nodes, target);
        if (destDir?.kind === "directory") {
          destDir.expanded = true;
          if (destDir.children !== null) {
            destDir.children = sortNodes([...destDir.children, moved]);
          } else {
            destDir.loading = true;
            try {
              const entries = await sol.files.list(workspace.token, destDir.path, callOptions());
              destDir.children = createNodes(entries, destDir.path);
            } finally {
              destDir.loading = false;
            }
          }
        }
      }
      selectedFolder.value = target;
    } catch (cause) {
      await notify(`移动失败：${messageOf(cause)}`, "error");
    }
    return;
  }
  if (node.kind === "directory" && isWithin(target, node.path)) {
    await notify("不能把分组移动到自身或子分组里", "info");
    return;
  }
  const destination = reparentPath(node.path, target);
  if (destination === node.path) return;
  const clash = findNode(activeWorkspace.value?.nodes ?? [], destination);
  if (clash) {
    await notify(`目标位置已有同名${clash.kind === "file" ? "笔记" : "分组"}`, "error");
    return;
  }
  try {
    const oldPath = node.path;
    const nodes = activeWorkspace.value?.nodes ?? [];
    const keep = expandedGroups(nodes);
    if (target) keep.add(target);
    const keys =
      node.kind === "directory"
        ? await sol.storage.fileList(`${NOTES_PREFIX}${oldPath}/`, callOptions())
        : [`${NOTES_PREFIX}${oldPath}`];
    for (const key of keys) {
      const relative = key.slice(NOTES_PREFIX.length);
      const next = replaceGroupPrefix(relative, oldPath, destination);
      const text = await sol.storage.fileRead(key, callOptions());
      if (text === null) {
        throw new Error(`源笔记「${relative}」不存在，操作已中止`);
      }
      await sol.storage.fileWrite(`${NOTES_PREFIX}${next}`, text, callOptions());
      await sol.storage.fileRemove(key, callOptions());
    }
    retargetNoteTabs(oldPath, destination);
    selectedGroup.value = target;
    await loadLibrary(keep);
  } catch (cause) {
    await notify(`移动失败：${messageOf(cause)}`, "error");
  }
}

function closeMenus(): void {
  treeMenu.value = null;
  tabMenu.value = null;
  blockMenu.value = null;
  workspaceMenuOpen.value = false;
}

function openBlockMenu(x: number, y: number): void {
  closeMenus();
  blockMenu.value = {
    x: Math.max(8, Math.min(x, window.innerWidth - 200)),
    y: Math.max(8, Math.min(y, window.innerHeight - 360)),
  };
}

function openTabMenu(id: string, event: MouseEvent): void {
  closeMenus();
  const x = Math.min(event.clientX, window.innerWidth - 200);
  const y = Math.min(event.clientY, window.innerHeight - 220);
  tabMenu.value = { tabId: id, x: Math.max(8, x), y: Math.max(8, y) };
}

function openTreeMenu(node: TreeNode, event: MouseEvent): void {
  closeMenus();
  const x = Math.min(event.clientX, window.innerWidth - 200);
  const y = Math.min(event.clientY, window.innerHeight - 240);
  treeMenu.value = { node, x: Math.max(8, x), y: Math.max(8, y) };
}

function runMenuItem(item: MenuItem): void {
  if (item.disabled || item.divider) return;
  treeMenu.value = null;
  tabMenu.value = null;
  blockMenu.value = null;
  item.run?.();
}

/* ---------- 文内搜索 & 全局搜索 ---------- */

function clearReadingHighlights(): void {
  const root = docContentRef.value?.querySelector<HTMLElement>(".sol-preview");
  if (!root) return;
  const marks = root.querySelectorAll<HTMLElement>("mark.sol-search-match");
  if (!marks.length) return;
  const parents = new Set<Node>();
  for (const mark of marks) {
    const parent = mark.parentNode;
    if (!parent) continue;
    parents.add(parent);
    parent.replaceChild(document.createTextNode(mark.textContent ?? ""), mark);
  }
  for (const parent of parents) parent.normalize();
}

function applyReadingHighlights(
  query: string,
  activeIndex: number,
  caseSensitive: boolean,
  scroll: boolean,
): number {
  clearReadingHighlights();
  const root = docContentRef.value?.querySelector<HTMLElement>(".sol-preview");
  if (!root || !query) return 0;

  const needle = caseSensitive ? query : query.toLowerCase();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const textNodes: Text[] = [];
  let current = walker.nextNode();
  while (current) {
    if (current.nodeValue) textNodes.push(current as Text);
    current = walker.nextNode();
  }

  const hits: Array<{ node: Text; offsets: number[] }> = [];
  let total = 0;
  for (const node of textNodes) {
    const text = node.nodeValue ?? "";
    const haystack = caseSensitive ? text : text.toLowerCase();
    const offsets: number[] = [];
    let cursor = 0;
    while (cursor <= haystack.length - needle.length) {
      const found = haystack.indexOf(needle, cursor);
      if (found < 0) break;
      offsets.push(found);
      total++;
      cursor = found + needle.length;
    }
    if (offsets.length) hits.push({ node, offsets });
  }

  if (!total) return 0;
  const normalizedActive = ((activeIndex % total) + total) % total;
  let running = 0;
  let activeMark: HTMLElement | null = null;

  for (const hit of hits) {
    const text = hit.node.nodeValue ?? "";
    const fragment = document.createDocumentFragment();
    let cursor = 0;
    for (const offset of hit.offsets) {
      if (offset > cursor) {
        fragment.appendChild(document.createTextNode(text.slice(cursor, offset)));
      }
      const mark = document.createElement("mark");
      const isCurrent = running === normalizedActive;
      mark.className = isCurrent ? "sol-search-match is-current" : "sol-search-match";
      mark.textContent = text.slice(offset, offset + query.length);
      if (isCurrent) activeMark = mark;
      fragment.appendChild(mark);
      running++;
      cursor = offset + query.length;
    }
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    hit.node.parentNode?.replaceChild(fragment, hit.node);
  }

  if (scroll && activeMark) {
    activeMark.scrollIntoView({ block: "center", behavior: "smooth" });
  }
  return total;
}

function applyFileFind(scroll = true): void {
  const tab = activeTab.value;
  const query = fileFindOpen.value ? fileFindQuery.value : "";
  if (!tab || !query) {
    fileFindCount.value = 0;
    editorRef.value?.setSearch("", 0, fileFindCaseSensitive.value, false);
    clearReadingHighlights();
    return;
  }

  if (viewMode.value === "source") {
    const matches = findTextMatches(tab.content, query, {
      caseSensitive: fileFindCaseSensitive.value,
    });
    fileFindCount.value = matches.length;
    if (!matches.length) return;
    const normalized = ((fileFindIndex.value % matches.length) + matches.length) % matches.length;
    fileFindIndex.value = normalized;
    const match = matches[normalized]!;
    const element = sourceRef.value;
    if (element && scroll) {
      element.setSelectionRange(match.start, match.end);
      const lineHeight = Number.parseFloat(getComputedStyle(element).lineHeight) || 24;
      element.scrollTop = Math.max(0, match.line * lineHeight - element.clientHeight / 3);
      tab.caret = match.start;
      tab.scrollTop = element.scrollTop;
      updateCursor();
    }
    return;
  }

  if (viewMode.value === "typora") {
    const count =
      editorRef.value?.setSearch(query, fileFindIndex.value, fileFindCaseSensitive.value, scroll) ??
      0;
    fileFindCount.value = count;
    if (count > 0) {
      fileFindIndex.value = ((fileFindIndex.value % count) + count) % count;
    }
    return;
  }

  const count = applyReadingHighlights(
    query,
    fileFindIndex.value,
    fileFindCaseSensitive.value,
    scroll,
  );
  fileFindCount.value = count;
  if (count > 0) {
    fileFindIndex.value = ((fileFindIndex.value % count) + count) % count;
  }
}

function onEditorSearchCount(count: number): void {
  fileFindCount.value = count;
  if (count > 0 && fileFindIndex.value >= count) {
    fileFindIndex.value = count - 1;
  }
}

function selectedEditorText(): string {
  if (viewMode.value === "source" && sourceRef.value) {
    const { selectionStart, selectionEnd, value } = sourceRef.value;
    if (selectionEnd > selectionStart) {
      const picked = value.slice(selectionStart, selectionEnd);
      if (!picked.includes("\n") && picked.length <= 80) return picked;
    }
  }
  const selection = window.getSelection()?.toString() ?? "";
  if (selection && !selection.includes("\n") && selection.length <= 80) return selection;
  return "";
}

function openFileFind(
  initialQuery?: string,
  initialIndex = 0,
  focusInput = true,
  withReplace = false,
): void {
  if (!activeTab.value) return;
  const seed = initialQuery !== undefined ? initialQuery : selectedEditorText();
  if (seed) fileFindQuery.value = seed;
  fileFindIndex.value = initialIndex;
  fileFindOpen.value = true;
  if (withReplace) fileReplaceExpanded.value = true;
  void nextTick(() => {
    applyFileFind(true);
    if (focusInput) {
      if (withReplace && fileFindQuery.value) {
        fileReplaceInputRef.value?.focus();
        fileReplaceInputRef.value?.select();
      } else {
        fileFindInputRef.value?.focus();
        fileFindInputRef.value?.select();
      }
    }
  });
}

function applyTabContentReplacement(tab: OpenTab, nextContent: string): void {
  tab.content = nextContent;
  tab.status = "idle";
  promoteTab(tab);
  scheduleSave(tab);
  if (activeTab.value?.id === tab.id && viewMode.value === "typora") {
    editorRef.value?.replaceMarkdown(nextContent);
  }
}

function replaceFileFindNext(): void {
  const tab = activeTab.value;
  const query = fileFindQuery.value;
  if (!tab || !query || viewMode.value === "reading") return;
  const matches = findTextMatches(tab.content, query, {
    caseSensitive: fileFindCaseSensitive.value,
  });
  if (!matches.length) return;
  const normalized = ((fileFindIndex.value % matches.length) + matches.length) % matches.length;
  const target = matches[normalized]!;
  const res = replaceSingleTextMatch(
    tab.content,
    target.start,
    target.end,
    query,
    fileReplaceQuery.value,
    { caseSensitive: fileFindCaseSensitive.value },
  );
  if (!res.replaced) return;
  applyTabContentReplacement(tab, res.text);
  void nextTick(() => applyFileFind(true));
}

function replaceFileFindAll(): void {
  const tab = activeTab.value;
  const query = fileFindQuery.value;
  if (!tab || !query || viewMode.value === "reading") return;
  const res = replaceAllText(tab.content, query, fileReplaceQuery.value, {
    caseSensitive: fileFindCaseSensitive.value,
  });
  if (res.count === 0) return;
  applyTabContentReplacement(tab, res.text);
  void notify(`已替换 ${res.count} 处`, "success");
  void nextTick(() => applyFileFind(false));
}

function closeFileFind(): void {
  if (!fileFindOpen.value) return;
  fileFindOpen.value = false;
  fileFindCount.value = 0;
  editorRef.value?.setSearch("", 0, fileFindCaseSensitive.value, false);
  clearReadingHighlights();
  void nextTick(() => focusEditor());
}

function stepFileFind(delta: number): void {
  if (!fileFindQuery.value) return;
  if (fileFindCount.value > 0) {
    fileFindIndex.value = (fileFindIndex.value + delta + fileFindCount.value) % fileFindCount.value;
  } else {
    fileFindIndex.value = 0;
  }
  applyFileFind(true);
}

watch([fileFindQuery, fileFindCaseSensitive], () => {
  if (!fileFindOpen.value) return;
  fileFindIndex.value = 0;
  void nextTick(() => applyFileFind(true));
});

watch([activeId, viewMode], () => {
  if (!fileFindOpen.value) return;
  void nextTick(() => {
    // 切换标签或视图模式后重新挂载高亮
    applyFileFind(false);
  });
});

watch(previewHtml, () => {
  if (viewMode.value === "reading") {
    void nextTick(() => {
      syncReadingCodeBlockSummary();
      hydrateReadingImages();
      if (fileFindOpen.value) applyFileFind(false);
    });
  }
});

watch(viewMode, (mode) => {
  if (mode === "source") {
    codeBlockSummary.value = { total: 0, collapsed: 0 };
  } else if (mode === "reading") {
    void nextTick(() => {
      syncReadingCodeBlockSummary();
      hydrateReadingImages();
    });
  }
});

function openGlobalSearch(initialQuery?: string, withReplace = false): void {
  closeMenus();
  const seed = initialQuery !== undefined ? initialQuery : selectedEditorText();
  if (seed) globalSearchQuery.value = seed;
  globalSearchOpen.value = true;
  if (withReplace) globalReplaceExpanded.value = true;
  globalSearchActiveIndex.value = 0;
  void nextTick(() => {
    if (withReplace && globalSearchQuery.value) {
      globalReplaceInputRef.value?.focus();
      globalReplaceInputRef.value?.select();
    } else {
      globalSearchInputRef.value?.focus();
      globalSearchInputRef.value?.select();
    }
    if (globalSearchQuery.value) scheduleGlobalSearch(0);
  });
}

function closeGlobalSearch(): void {
  if (!globalSearchOpen.value) return;
  globalSearchOpen.value = false;
  void nextTick(() => focusEditor());
}

function toggleGlobalReplaceBar(): void {
  globalReplaceExpanded.value = !globalReplaceExpanded.value;
  if (globalReplaceExpanded.value) {
    void nextTick(() => globalReplaceInputRef.value?.focus());
  } else {
    void nextTick(() => globalSearchInputRef.value?.focus());
  }
}

function stepGlobalSearch(delta: number): void {
  const total = globalSearchFlatItems.value.length;
  if (!total) return;
  globalSearchActiveIndex.value = (globalSearchActiveIndex.value + delta + total) % total;
  void nextTick(() => {
    const el = globalSearchBodyRef.value?.querySelector<HTMLElement>(
      `[data-search-index="${globalSearchActiveIndex.value}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
  });
}

function confirmGlobalSearch(): void {
  const item = globalSearchFlatItems.value[globalSearchActiveIndex.value];
  if (item) void openGlobalResult(item.result, item.match);
}

function scheduleGlobalSearch(delay = 180): void {
  clearTimeout(globalSearchTimer);
  if (!globalSearchQuery.value) {
    globalSearchSeq++;
    globalSearchResults.value = [];
    globalSearchInvalidRegex.value = false;
    globalSearchBusy.value = false;
    return;
  }
  globalSearchTimer = setTimeout(() => void runGlobalSearch(), delay);
}

async function runGlobalSearch(): Promise<void> {
  const query = globalSearchQuery.value;
  const seq = ++globalSearchSeq;
  if (!query) {
    globalSearchResults.value = [];
    globalSearchInvalidRegex.value = false;
    globalSearchBusy.value = false;
    return;
  }

  const opts = globalSearchOptions.value;
  const { invalid } = buildSearchRegex(query, opts);
  if (invalid) {
    globalSearchInvalidRegex.value = true;
    globalSearchResults.value = [];
    globalSearchBusy.value = false;
    return;
  }
  globalSearchInvalidRegex.value = false;
  globalSearchBusy.value = true;
  const caseSensitive = Boolean(opts.caseSensitive);
  const openContentById = new Map<string, string>();
  for (const tab of tabs.value) {
    openContentById.set(tab.id, tab.content);
  }

  const targetWorkspaces =
    globalSearchScope.value === "all"
      ? workspaces.value
      : activeWorkspace.value
        ? [activeWorkspace.value]
        : [];

  const collected: GlobalSearchResult[] = [];
  const MAX_FOLDER_FILES = 400;
  const MAX_FOLDER_DEPTH = 10;

  try {
    // 0. 已打开的临时笔记
    for (const tab of tabs.value) {
      if (seq !== globalSearchSeq) return;
      if (tab.source.kind !== "scratch") continue;
      const matches = searchDocumentLines(tab.content, query, { ...opts, maxMatches: 30 });
      const nameMatched = !opts.regexp && matchesFileName(tab.name, tab.name, query, caseSensitive);
      if (nameMatched || matches.length) {
        collected.push({
          id: tab.id,
          workspaceId: "__scratch__",
          workspaceName: "临时笔记",
          workspaceKind: "scratch",
          name: tab.name,
          relativePath: tab.name,
          displayDir: "临时笔记",
          nameMatched,
          matches,
          seed: {
            id: tab.id,
            name: tab.name,
            pathLabel: tab.pathLabel,
            source: tab.source,
          },
        });
      }
    }

    for (const workspace of targetWorkspaces) {
      if (seq !== globalSearchSeq) return;

      if (workspace.kind === "notes") {
        let keys: string[] = [];
        try {
          keys = await sol.storage.fileList(NOTES_PREFIX, callOptions());
        } catch {
          continue;
        }
        for (const key of keys) {
          if (seq !== globalSearchSeq) return;
          const relative = key.slice(NOTES_PREFIX.length);
          if (!relative || relative.endsWith("/.group") || relative === ".group") continue;
          const segments = relative.split("/");
          const rawName = segments[segments.length - 1] ?? relative;
          const displayName = rawName.replace(/\.md$/i, "");
          const displayDir = segments.length > 1 ? segments.slice(0, -1).join(" / ") : "";
          const tabId = `note:${key}`;
          const nameMatched =
            !opts.regexp && matchesFileName(displayName, relative, query, caseSensitive);

          let content = openContentById.get(tabId);
          if (content === undefined) {
            try {
              content = (await sol.storage.fileRead(key, callOptions())) ?? "";
            } catch {
              content = "";
            }
          }
          const matches = searchDocumentLines(content, query, {
            ...opts,
            maxMatches: 30,
          });
          if (nameMatched || matches.length) {
            collected.push({
              id: tabId,
              workspaceId: workspace.id,
              workspaceName: workspace.name,
              workspaceKind: "notes",
              name: displayName,
              relativePath: relative,
              displayDir,
              nameMatched,
              matches,
              seed: {
                id: tabId,
                name: displayName,
                pathLabel: `我的笔记/${relative.replace(/\.md$/i, "")}`,
                source: { kind: "note", key },
              },
            });
          }
        }
        continue;
      }

      // 文件夹工作区
      if (!workspace.token || workspace.needsGrant) continue;
      const queue: Array<{ dir: string; depth: number }> = [{ dir: "", depth: 0 }];
      let scannedFiles = 0;

      while (queue.length && scannedFiles < MAX_FOLDER_FILES) {
        if (seq !== globalSearchSeq) return;
        const current = queue.shift()!;
        let entries;
        try {
          entries = await sol.files.list(workspace.token, current.dir, callOptions());
        } catch {
          continue;
        }
        for (const entry of entries) {
          if (seq !== globalSearchSeq) return;
          const relative = joinRelativePath(current.dir, entry.name);
          if (entry.kind === "directory") {
            if (current.depth < MAX_FOLDER_DEPTH && !shouldSkipSearchDirectory(entry.name)) {
              queue.push({ dir: relative, depth: current.depth + 1 });
            }
            continue;
          }
          if (!isDocumentFile(entry.name)) continue;
          scannedFiles++;
          if (scannedFiles > MAX_FOLDER_FILES) break;

          const tabId = `folder:${workspace.id}:${relative}`;
          const nameMatched =
            !opts.regexp && matchesFileName(entry.name, relative, query, caseSensitive);
          let content = openContentById.get(tabId);
          if (content === undefined) {
            try {
              content = await sol.files.readText(workspace.token, relative, callOptions());
            } catch {
              content = "";
            }
          }
          const matches = content
            ? searchDocumentLines(content, query, { ...opts, maxMatches: 30 })
            : [];
          if (nameMatched || matches.length) {
            collected.push({
              id: tabId,
              workspaceId: workspace.id,
              workspaceName: workspace.name,
              workspaceKind: "folder",
              name: entry.name,
              relativePath: relative,
              displayDir: parentOf(relative),
              nameMatched,
              matches,
              seed: {
                id: tabId,
                name: entry.name,
                pathLabel: joinDisplayPath(workspace.displayPath, relative, separatorOf(workspace)),
                source: {
                  kind: "folder",
                  workspaceId: workspace.id,
                  token: workspace.token,
                  relativePath: relative,
                },
              },
            });
          }
        }
      }
    }

    if (seq !== globalSearchSeq) return;
    collected.sort((a, b) => {
      if (a.nameMatched !== b.nameMatched) return a.nameMatched ? -1 : 1;
      return b.matches.length - a.matches.length;
    });
    globalSearchResults.value = collected;
    globalSearchActiveIndex.value = 0;
  } finally {
    if (seq === globalSearchSeq) globalSearchBusy.value = false;
  }
}

async function readGlobalResultContent(result: GlobalSearchResult): Promise<string | null> {
  const open = tabs.value.find((tab) => tab.id === result.id);
  if (open) return open.content;
  const source = result.seed.source;
  if (source.kind === "note") {
    return (await sol.storage.fileRead(source.key, callOptions()).catch(() => null)) ?? "";
  }
  if (source.kind === "folder") {
    return await sol.files
      .readText(source.token, source.relativePath, callOptions())
      .catch(() => null);
  }
  return null;
}

async function writeGlobalResultContent(
  result: GlobalSearchResult,
  nextContent: string,
): Promise<boolean> {
  const open = tabs.value.find((tab) => tab.id === result.id);
  const source = result.seed.source;
  if (source.kind === "scratch") {
    if (!open) return false;
    open.content = nextContent;
    open.status = "idle";
    schedulePersistScratchTabs();
    if (activeTab.value?.id === open.id && viewMode.value === "typora") {
      editorRef.value?.replaceMarkdown(nextContent);
    }
    return true;
  }
  if (source.kind === "note") {
    try {
      await sol.storage.fileWrite(source.key, nextContent, callOptions());
      if (open) {
        open.content = nextContent;
        open.savedContent = nextContent;
        open.status = "saved";
        if (activeTab.value?.id === open.id && viewMode.value === "typora") {
          editorRef.value?.replaceMarkdown(nextContent);
        }
      }
      return true;
    } catch {
      return false;
    }
  }
  if (source.kind === "folder") {
    try {
      await sol.files.writeText(
        source.token,
        source.relativePath,
        nextContent,
        true,
        callOptions(),
      );
      if (open) {
        open.content = nextContent;
        open.savedContent = nextContent;
        open.status = "saved";
        if (activeTab.value?.id === open.id && viewMode.value === "typora") {
          editorRef.value?.replaceMarkdown(nextContent);
        }
      }
      return true;
    } catch {
      return false;
    }
  }
  return false;
}

async function replaceGlobalFile(result: GlobalSearchResult): Promise<void> {
  if (globalReplacing.value || !globalSearchQuery.value || globalSearchInvalidRegex.value) return;
  globalReplacing.value = true;
  try {
    const content = await readGlobalResultContent(result);
    if (content === null) {
      void notify("无法读取目标文档", "error");
      return;
    }
    const res = replaceAllText(
      content,
      globalSearchQuery.value,
      globalReplaceQuery.value,
      globalSearchOptions.value,
    );
    if (res.invalid) {
      globalSearchInvalidRegex.value = true;
      return;
    }
    if (res.count === 0) return;
    const ok = await writeGlobalResultContent(result, res.text);
    if (!ok) {
      void notify("写入文档失败，未能完成替换", "error");
      return;
    }
    void notify(`已替换 ${res.count} 处`, "success");
    await runGlobalSearch();
  } finally {
    globalReplacing.value = false;
  }
}

async function replaceGlobalHit(result: GlobalSearchResult, match: LineMatch): Promise<void> {
  if (globalReplacing.value || !globalSearchQuery.value || globalSearchInvalidRegex.value) return;
  globalReplacing.value = true;
  try {
    const content = await readGlobalResultContent(result);
    if (content === null) {
      void notify("无法读取目标文档", "error");
      return;
    }
    const res = replaceSingleTextMatch(
      content,
      match.start,
      match.end,
      globalSearchQuery.value,
      globalReplaceQuery.value,
      globalSearchOptions.value,
    );
    if (!res.replaced) return;
    const ok = await writeGlobalResultContent(result, res.text);
    if (!ok) {
      void notify("写入文档失败，未能完成替换", "error");
      return;
    }
    void notify("已替换 1 处", "success");
    await runGlobalSearch();
  } finally {
    globalReplacing.value = false;
  }
}

async function replaceGlobalAll(): Promise<void> {
  if (globalReplacing.value || !globalSearchQuery.value || globalSearchInvalidRegex.value) return;
  const targets = globalSearchResults.value.filter((item) => item.matches.length > 0);
  if (!targets.length) return;
  globalReplacing.value = true;
  let totalCount = 0;
  let touchedFiles = 0;
  let failedFiles = 0;
  try {
    for (const result of targets) {
      const content = await readGlobalResultContent(result);
      if (content === null) {
        failedFiles += 1;
        continue;
      }
      const res = replaceAllText(
        content,
        globalSearchQuery.value,
        globalReplaceQuery.value,
        globalSearchOptions.value,
      );
      if (res.invalid) {
        globalSearchInvalidRegex.value = true;
        return;
      }
      if (res.count === 0) continue;
      const ok = await writeGlobalResultContent(result, res.text);
      if (ok) {
        totalCount += res.count;
        touchedFiles += 1;
      } else {
        failedFiles += 1;
      }
    }
    if (totalCount > 0) {
      const suffix = failedFiles > 0 ? `（${failedFiles} 个文件写入失败）` : "";
      void notify(`已替换 ${totalCount} 处（${touchedFiles} 个文件）${suffix}`, "success");
    } else if (failedFiles > 0) {
      void notify("替换失败：目标文档不可写入", "error");
    }
    await runGlobalSearch();
  } finally {
    globalReplacing.value = false;
  }
}

async function openGlobalResult(result: GlobalSearchResult, match?: LineMatch): Promise<void> {
  globalSearchOpen.value = false;
  await openTab(result.seed, false);
  if (!match) return;
  const query = globalSearchQuery.value;
  if (!query) return;
  fileFindCaseSensitive.value = globalSearchCaseSensitive.value;
  fileFindQuery.value = query;
  fileFindIndex.value = match.matchIndex;
  fileFindOpen.value = true;
  await nextTick();
  applyFileFind(true);
}

watch(
  [
    globalSearchQuery,
    globalSearchCaseSensitive,
    globalSearchWholeWord,
    globalSearchRegexp,
    globalSearchScope,
  ],
  () => {
    if (globalSearchOpen.value) scheduleGlobalSearch();
  },
);

watch(activeWorkspaceId, () => {
  if (globalSearchOpen.value && globalSearchScope.value === "active") {
    scheduleGlobalSearch(0);
  }
});

/* ---------- 键盘与生命周期 ---------- */

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing || event.altKey || event.defaultPrevented) return;
  if (event.key === "Escape" && globalSearchOpen.value) {
    event.preventDefault();
    closeGlobalSearch();
    return;
  }
  if (event.key === "Escape" && fileFindOpen.value) {
    event.preventDefault();
    closeFileFind();
    return;
  }
  if (event.key === "Escape" && outlineOpen.value) {
    event.preventDefault();
    outlineOpen.value = false;
    return;
  }
  if (event.key === "Escape" && renamingPath.value) {
    event.preventDefault();
    cancelInlineRename();
    return;
  }
  if (
    event.key === "Escape" &&
    (treeMenu.value || tabMenu.value || blockMenu.value || workspaceMenuOpen.value)
  ) {
    event.preventDefault();
    closeMenus();
    return;
  }
  if (!(event.ctrlKey || event.metaKey)) return;
  const key = event.key.toLowerCase();
  // 正在正文里输入时把 Ctrl+B / Ctrl+I 交给浏览器做加粗、斜体。
  const editing = Boolean(
    (event.target as HTMLElement | null)?.closest?.('[contenteditable="true"], textarea'),
  );
  if (key === "h" && event.shiftKey) {
    event.preventDefault();
    if (globalSearchOpen.value && globalReplaceExpanded.value) closeGlobalSearch();
    else openGlobalSearch(undefined, true);
    return;
  }
  if (key === "h" && !event.shiftKey) {
    event.preventDefault();
    if (activeTab.value) openFileFind(undefined, 0, true, true);
    else openGlobalSearch(undefined, true);
    return;
  }
  if (
    (key === "f" && event.shiftKey) ||
    (key === "k" && !(editing && viewMode.value === "typora"))
  ) {
    event.preventDefault();
    if (globalSearchOpen.value) closeGlobalSearch();
    else openGlobalSearch();
    return;
  }
  if (key === "f") {
    event.preventDefault();
    if (activeTab.value) openFileFind();
    else openGlobalSearch();
    return;
  }
  if (key === "s") {
    event.preventDefault();
    if (event.shiftKey) void saveTabAs();
    else void saveActive();
    return;
  }
  if (key === "w") {
    if (!activeTab.value) return;
    event.preventDefault();
    void closeTab(activeId.value);
    return;
  }
  if (key === "b") {
    if (editing) return;
    event.preventDefault();
    sidebarOpen.value = !sidebarOpen.value;
    return;
  }
  if (key === "e") {
    event.preventDefault();
    cycleMode();
    return;
  }
  if (key === "n") {
    event.preventDefault();
    if (isLibrary.value) openNoteDialog();
    else openFileDialog();
    return;
  }
  if (key === "o") {
    event.preventDefault();
    if (event.shiftKey) {
      if (activeTab.value) outlineOpen.value = !outlineOpen.value;
    } else {
      void pickFiles();
    }
    return;
  }
  if (key === "tab" && event.shiftKey) {
    event.preventDefault();
    switchWorkspaceByOffset(-1);
    return;
  }
  if (key === "tab") {
    if (tabs.value.length < 2) return;
    event.preventDefault();
    stepTab(1);
  }
}

function onPointerDown(event: Event): void {
  const target = event.target as HTMLElement | null;
  if (target?.closest(".sol-context-menu")) return;
  treeMenu.value = null;
  tabMenu.value = null;
  blockMenu.value = null;
  if (target?.closest(".sol-workspace-menu") || target?.closest(".sol-workspace")) return;
  workspaceMenuOpen.value = false;
}

watch(dialog, (state) => {
  if (state) focusDialogInput();
});

function flushAll(): void {
  editorRef.value?.flush();
  persistScratchTabsNow();
  for (const tab of tabs.value) {
    clearTimer(tab.id);
    if (autoSave.value && tab.content !== tab.savedContent) void saveTab(tab, true);
  }
}

let scratchRestored = false;

onMounted(async () => {
  unsubscribers.push(
    sol.lifecycle.onEnter(async (next) => {
      context.value = next;
      await applySettings();
      const library = workspaces.value.find((workspace) => workspace.id === NOTES_WORKSPACE_ID);
      if (library && !library.nodes.length && !library.loading) await loadLibrary();
      await restoreFolders();
      if (!scratchRestored) {
        scratchRestored = true;
        await restoreScratchTabs();
      }
      const args =
        next.args && typeof next.args === "object" && !Array.isArray(next.args) ? next.args : null;
      const note = typeof args?.note === "string" ? args.note : "";
      const folder = typeof args?.folder === "string" ? args.folder : "";
      const file = typeof args?.file === "string" ? args.file : "";
      const targetWorkspace = typeof args?.workspace === "string" ? args.workspace : "";
      if (!hasInitializedSidebar) {
        hasInitializedSidebar = true;
        sidebarOpen.value =
          folderWorkspaces.value.length > 0 ||
          Boolean(folder) ||
          targetWorkspace === NOTES_WORKSPACE_ID;
      }
      if (note && !activeTab.value) {
        await openNoteByPath(note);
      } else if (folder && file && !activeTab.value) {
        await openFolderFileByPath(folder, file);
      } else if (folder && !activeTab.value) {
        sidebarOpen.value = true;
        await openFolderWorkspaceByPath(folder);
      } else if (targetWorkspace === NOTES_WORKSPACE_ID && !activeTab.value) {
        sidebarOpen.value = true;
        await switchWorkspace(NOTES_WORKSPACE_ID);
      } else {
        const matchedText =
          next.input?.kind === "text"
            ? next.input.text
            : looksLikeMarkdown(next.query)
              ? next.query
              : "";
        if (matchedText.trim()) createScratchNote(matchedText);
        else if (!activeTab.value) createScratchNote();
      }
      await nextTick();
      if (activeTab.value) {
        restorePosition();
        focusEditor();
      }
    }),
    sol.lifecycle.onHide(() => flushAll()),
    sol.settings.onChange((snapshot) => readPreferences(snapshot.values, snapshot.revision)),
    sol.ui.onDefaultAction((event) => {
      if (event.action !== "escape") return;
      if (globalSearchOpen.value) {
        event.preventDefault();
        closeGlobalSearch();
        return;
      }
      if (fileFindOpen.value) {
        event.preventDefault();
        closeFileFind();
        return;
      }
      if (outlineOpen.value) {
        event.preventDefault();
        outlineOpen.value = false;
        return;
      }
      if (renamingPath.value) {
        event.preventDefault();
        cancelInlineRename();
        return;
      }
      if (dialog.value) {
        event.preventDefault();
        closeDialog();
        return;
      }
      if (treeMenu.value || tabMenu.value || blockMenu.value || workspaceMenuOpen.value) {
        event.preventDefault();
        treeMenu.value = null;
        tabMenu.value = null;
        blockMenu.value = null;
        workspaceMenuOpen.value = false;
        return;
      }
      if (viewMode.value === "typora" && editorRef.value?.dismissOverlays()) {
        event.preventDefault();
        return;
      }
      if (
        viewMode.value === "typora" &&
        document.activeElement?.closest('[contenteditable="true"]')
      ) {
        event.preventDefault();
        (document.activeElement as HTMLElement).blur();
      }
    }),
  );
  window.addEventListener("keydown", onKeydown);
  window.addEventListener("pointerdown", onPointerDown, true);
  window.addEventListener("mousedown", onPointerDown, true);
  window.addEventListener("blur", closeMenus);
  window.addEventListener("resize", closeMenus);
  await sol.commands.ready();
});

onBeforeUnmount(() => {
  editorRef.value?.flush();
  persistScratchTabsNow();
  for (const [tabId, timer] of saveTimers.entries()) {
    clearTimeout(timer);
    const pendingTab = tabs.value.find((tab) => tab.id === tabId);
    if (pendingTab && pendingTab.source.kind !== "scratch") {
      void saveTab(pendingTab, true);
    }
  }
  saveTimers.clear();
  for (const unsubscribe of unsubscribers) unsubscribe();
  window.removeEventListener("keydown", onKeydown);
  window.removeEventListener("pointerdown", onPointerDown, true);
  window.removeEventListener("mousedown", onPointerDown, true);
  window.removeEventListener("blur", closeMenus);
  window.removeEventListener("resize", closeMenus);
  clearTimeout(globalSearchTimer);
});
</script>

<template>
  <div class="sol-ide">
    <div class="sol-ide-main">
      <aside
        class="sol-sidebar"
        :class="{ 'is-collapsed': !sidebarOpen, 'is-resizing': resizingSidebar }"
        :style="{ width: sidebarOpen ? `${sidebarWidth}px` : '0px' }"
        :aria-hidden="!sidebarOpen"
      >
        <div
          class="sol-sidebar-inner"
          :style="{ width: `${sidebarWidth}px` }"
          :inert="!sidebarOpen"
        >
          <div class="sol-sidebar-header">
            <div class="sol-sidebar-header-left">
              <button
                type="button"
                class="sol-workspace"
                :class="{ 'is-open': workspaceMenuOpen }"
                :title="activeWorkspace?.displayPath ?? ''"
                :aria-expanded="workspaceMenuOpen"
                @click.stop="workspaceMenuOpen = !workspaceMenuOpen"
              >
                <PhBookOpen
                  v-if="isLibrary"
                  class="size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <PhFolder
                  v-else
                  class="size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <span class="min-w-0 flex-1 truncate text-left">
                  {{ activeWorkspace?.name ?? "我的笔记" }}
                </span>
                <PhCaretDown class="size-3 shrink-0 opacity-65" aria-hidden="true" />
              </button>
            </div>

            <div class="sol-sidebar-header-actions">
              <template v-if="isLibrary">
                <button
                  type="button"
                  class="sol-icon-button sol-icon-button-sm"
                  :title="`新建笔记 (${modPrefix}N)`"
                  aria-label="新建笔记"
                  @click="openNoteDialog()"
                >
                  <PhNotePencil class="size-3.5" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  class="sol-icon-button sol-icon-button-sm"
                  title="新建分组"
                  aria-label="新建分组"
                  @click="openGroupDialog()"
                >
                  <PhFolderPlus class="size-3.5" aria-hidden="true" />
                </button>
              </template>
              <template v-else>
                <button
                  type="button"
                  class="sol-icon-button sol-icon-button-sm"
                  :title="`新建文件 (${modPrefix}N)`"
                  aria-label="新建文件"
                  @click="openFileDialog()"
                >
                  <PhFilePlus class="size-3.5" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  class="sol-icon-button sol-icon-button-sm"
                  title="新建文件夹"
                  aria-label="新建文件夹"
                  @click="openFolderDialog()"
                >
                  <PhFolderPlus class="size-3.5" aria-hidden="true" />
                </button>
              </template>
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                title="刷新"
                aria-label="刷新"
                :disabled="activeWorkspace?.loading"
                @click="reloadWorkspace()"
              >
                <PhArrowClockwise class="size-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="sol-icon-button sol-icon-button-sm"
                :title="`折叠侧边栏 (${modPrefix}B)`"
                aria-label="折叠侧边栏"
                @click="sidebarOpen = false"
              >
                <PhSidebarSimple class="size-3.5" aria-hidden="true" />
              </button>
            </div>

            <div v-if="workspaceMenuOpen" class="sol-workspace-menu" role="menu" @pointerdown.stop>
              <button
                type="button"
                class="sol-workspace-item"
                :class="{ 'is-active': isLibrary }"
                :title="`我的笔记　${modPrefix}点击在新窗口打开`"
                @click="onWorkspacePick(NOTES_WORKSPACE_ID, $event)"
              >
                <PhBookOpen class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="min-w-0 flex-1 truncate text-left">我的笔记</span>
                <span class="text-[11px] text-muted-foreground tabular-nums">
                  {{ libraryNoteCount }}
                </span>
                <span v-if="isLibrary" class="sol-workspace-check">
                  <PhCheck class="size-3.5" aria-hidden="true" />
                </span>
              </button>
              <div v-if="folderWorkspaces.length" class="sol-workspace-divider"></div>
              <div
                v-for="workspace in folderWorkspaces"
                :key="workspace.id"
                class="sol-workspace-line"
                :class="{ 'is-active': workspace.id === activeWorkspaceId }"
              >
                <button
                  type="button"
                  class="sol-workspace-pick"
                  :title="`${workspace.displayPath}　${modPrefix}点击在新窗口打开`"
                  @click="onWorkspacePick(workspace.id, $event)"
                >
                  <PhFolder class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span class="min-w-0 flex-1 truncate">{{ workspace.name }}</span>
                </button>
                <span class="sol-workspace-tail">
                  <PhCheck
                    v-if="workspace.id === activeWorkspaceId"
                    class="sol-workspace-check-icon size-3.5"
                    aria-hidden="true"
                  />
                  <button
                    type="button"
                    class="sol-workspace-remove"
                    :aria-label="`移除 ${workspace.name}`"
                    title="移除文件夹"
                    @click.stop="removeWorkspace(workspace.id)"
                  >
                    <PhX class="size-3" aria-hidden="true" />
                  </button>
                </span>
              </div>
              <div class="sol-workspace-divider"></div>
              <button type="button" class="sol-workspace-item" :disabled="busy" @click="addFolder">
                <PhFolderPlus class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="min-w-0 flex-1 truncate text-left">添加文件夹…</span>
              </button>
              <button
                type="button"
                class="sol-workspace-item"
                @click="
                  workspaceMenuOpen = false;
                  pickFiles();
                "
              >
                <PhFilePlus class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span class="min-w-0 flex-1 truncate text-left">打开本地文件…</span>
                <span class="text-[11px] text-muted-foreground">{{ modPrefix }}O</span>
              </button>
            </div>
          </div>

          <div class="sol-sidebar-tabs">
            <Tabs v-model="sidebarTab" class="gap-0">
              <TabsList
                class="grid h-7 w-full grid-cols-2 gap-0.5 rounded-[7px] border border-border-subtle bg-muted/60 p-[2px]"
                aria-label="侧栏视图"
              >
                <TabsTrigger
                  value="files"
                  class="mb-0 h-full rounded-[5px] border border-transparent px-2 text-[11.5px] font-medium text-muted-foreground data-[state=active]:border-border-subtle data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-xs"
                >
                  文件
                </TabsTrigger>
                <TabsTrigger
                  value="outline"
                  class="mb-0 h-full rounded-[5px] border border-transparent px-2 text-[11.5px] font-medium text-muted-foreground data-[state=active]:border-border-subtle data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-xs"
                >
                  大纲
                </TabsTrigger>
              </TabsList>
            </Tabs>
          </div>

          <ScrollArea
            class="min-h-0 flex-1"
            @contextmenu.self.prevent="openSidebarEmptyMenu($event)"
          >
            <div
              class="sol-sidebar-scroll-inner"
              @contextmenu.self.prevent="openSidebarEmptyMenu($event)"
            >
              <template v-if="sidebarTab === 'files'">
                <div
                  v-if="!activeWorkspace"
                  class="px-2 py-6 text-center text-[12px] text-muted-foreground"
                >
                  正在准备笔记库…
                </div>
                <div
                  v-else-if="activeWorkspace.loading && !visibleWorkspaceNodes.length"
                  class="sol-tree-hint"
                  style="padding-left: 10px"
                >
                  读取中…
                </div>
                <div
                  v-else-if="
                    !visibleWorkspaceNodes.length &&
                    !activeWorkspace.loading &&
                    !activeWorkspace.error
                  "
                  class="sol-sidebar-empty"
                >
                  <div class="sol-sidebar-empty-icon">
                    <PhNote class="size-5 text-muted-foreground" aria-hidden="true" />
                  </div>
                  <p class="text-[12.5px] font-medium text-foreground">
                    {{ isLibrary ? "还没有笔记" : "没有 Markdown 文件" }}
                  </p>
                  <p class="text-[11.5px] leading-relaxed text-muted-foreground">
                    {{ isLibrary ? "新建笔记，或用分组整理主题" : "可以在这里新建文件或文件夹" }}
                  </p>
                  <div v-if="isLibrary" class="mt-2 flex w-full flex-col gap-1.5">
                    <Button size="sm" @click="openNoteDialog()">新建第一篇笔记</Button>
                    <Button size="sm" variant="outline" @click="openGroupDialog()">新建分组</Button>
                  </div>
                  <div v-else class="mt-2 flex w-full flex-col gap-1.5">
                    <Button size="sm" @click="openFileDialog()">新建文件</Button>
                    <Button size="sm" variant="outline" @click="openFolderDialog()"
                      >新建文件夹</Button
                    >
                  </div>
                </div>
                <template v-else>
                  <p v-if="activeWorkspace.error" class="sol-tree-hint text-destructive">
                    {{ activeWorkspace.error }}
                  </p>
                  <Button
                    v-if="activeWorkspace.needsGrant"
                    size="sm"
                    variant="outline"
                    class="mx-1 mb-1"
                    @click="addFolder()"
                  >
                    重新授权文件夹
                  </Button>
                  <FileTreeItem
                    v-for="node in visibleWorkspaceNodes"
                    :key="node.path"
                    :node="node"
                    :depth="0"
                    :active-path="activeRelative"
                    :selected-path="selectedGroup"
                    :variant="isLibrary ? 'library' : 'folder'"
                    :dragging-path="draggingNode?.path ?? ''"
                    :drop-target="dropTargetPath"
                    :renaming-path="renamingPath"
                    :renaming-value="renamingValue"
                    @toggle="handleToggle"
                    @open="handleOpen"
                    @open-new="handleOpenNew"
                    @pin="handlePin"
                    @create-note="
                      isLibrary ? openNoteDialog($event.path) : openFileDialog($event.path)
                    "
                    @contextmenu="openTreeMenu"
                    @pointer-down-node="beginPointerDrag"
                    @update:renaming-value="renamingValue = $event"
                    @commit-rename="commitInlineRename"
                    @cancel-rename="cancelInlineRename"
                  />
                  <div
                    v-if="canDragNodes && draggingNode"
                    class="sol-drop-root"
                    :class="{ 'is-over': dropValid && dropTargetPath === '' }"
                  >
                    拖到此处移回根目录
                  </div>
                </template>
              </template>

              <template v-else>
                <div
                  v-if="!outline.length"
                  class="px-2 py-6 text-center text-[12px] text-muted-foreground"
                >
                  {{ activeTab ? "当前文档没有标题" : "打开笔记后显示标题大纲" }}
                </div>
                <button
                  v-for="(item, index) in outline"
                  :key="`${item.line}-${index}`"
                  type="button"
                  class="sol-outline-row"
                  :style="{ paddingLeft: `${8 + (item.level - 1) * 10}px` }"
                  :title="item.text"
                  @click="jumpToHeading(item.line)"
                >
                  <span class="truncate">{{ item.text }}</span>
                </button>
              </template>
            </div>
          </ScrollArea>
        </div>
      </aside>

      <div
        v-if="sidebarOpen"
        class="sol-resizer"
        :class="{ 'is-dragging': resizingSidebar }"
        @pointerdown="startSidebarResize"
      />

      <main class="sol-workspace-pane">
        <div class="sol-top-strip">
          <div class="sol-top-left-actions" :class="{ 'is-hidden': sidebarOpen }">
            <button
              type="button"
              class="sol-icon-button"
              :title="`展开侧边栏 (${modPrefix}B)`"
              aria-label="展开侧边栏"
              :tabindex="sidebarOpen ? -1 : 0"
              @click="sidebarOpen = true"
            >
              <PhSidebarSimple class="size-4" aria-hidden="true" />
            </button>
          </div>

          <TabBar
            :tabs="tabSummaries"
            :active-id="activeId"
            @select="activate"
            @close="closeTab"
            @pin="pinTab"
            @create="createScratchNote"
            @reorder="reorderTabs"
            @contextmenu="openTabMenu"
          />

          <div class="sol-top-right-actions">
            <div v-if="activeTab" class="sol-segmented" role="group" aria-label="视图模式">
              <button
                v-for="mode in viewModes"
                :key="mode.value"
                type="button"
                class="sol-segment sol-segment-icon"
                :class="viewMode === mode.value ? 'is-active' : ''"
                :title="`${mode.label} (${modPrefix}E 切换)`"
                :aria-label="mode.label"
                :aria-pressed="viewMode === mode.value"
                @click="setMode(mode.value)"
              >
                <component :is="mode.icon" class="size-3.5" aria-hidden="true" />
              </button>
            </div>
            <button
              v-if="activeTab"
              type="button"
              class="sol-icon-button"
              :class="{ 'is-active': outlineOpen }"
              :title="`悬浮大纲 (${modShiftPrefix}O)`"
              aria-label="悬浮大纲"
              @click="outlineOpen = !outlineOpen"
            >
              <PhListBullets class="size-4" aria-hidden="true" />
            </button>
            <button
              v-if="activeTab && codeBlockSummary.total > 0 && viewMode !== 'source'"
              type="button"
              class="sol-icon-button"
              :class="{ 'is-active': allCodeBlocksCollapsed }"
              :title="allCodeBlocksCollapsed ? '展开全部代码块' : '折叠全部代码块'"
              :aria-label="allCodeBlocksCollapsed ? '展开全部代码块' : '折叠全部代码块'"
              @click="toggleFoldAllCodeBlocks"
            >
              <PhArrowsOutLineVertical
                v-if="allCodeBlocksCollapsed"
                class="size-4"
                aria-hidden="true"
              />
              <PhArrowsInLineVertical v-else class="size-4" aria-hidden="true" />
            </button>
            <button
              v-if="activeTab"
              type="button"
              class="sol-icon-button"
              :title="`保存 (${modPrefix}S)`"
              aria-label="保存"
              :disabled="
                activeTab.source.kind !== 'scratch' && activeTab.content === activeTab.savedContent
              "
              @click="saveActive"
            >
              <PhFloppyDisk class="size-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="sol-icon-button"
              :class="{ 'is-active': globalSearchOpen }"
              :title="`搜索文档 (${modPrefix}K / ${modShiftPrefix}F)`"
              aria-label="搜索文档"
              @click="openGlobalSearch()"
            >
              <PhMagnifyingGlass class="size-4" aria-hidden="true" />
            </button>
            <DropdownMenu>
              <DropdownMenuTrigger as-child>
                <button
                  type="button"
                  class="sol-icon-button"
                  title="更多操作"
                  aria-label="更多操作"
                >
                  <PhDotsThree class="size-4" aria-hidden="true" />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" class="min-w-52 border border-border">
                <DropdownMenuItem @select="pickFiles">
                  <PhFilePlus class="size-4" aria-hidden="true" /> 打开本地文件…
                </DropdownMenuItem>
                <DropdownMenuItem :disabled="busy" @select="addFolder">
                  <PhFolderOpen class="size-4" aria-hidden="true" /> 添加文件夹…
                </DropdownMenuItem>
                <DropdownMenuItem :disabled="!isLibrary" @select="openNoteDialog()">
                  <PhNotePencil class="size-4" aria-hidden="true" /> 新建笔记
                </DropdownMenuItem>
                <DropdownMenuItem v-if="!isLibrary" @select="openFolderDialog()">
                  <PhFolderPlus class="size-4" aria-hidden="true" /> 新建文件夹
                </DropdownMenuItem>
                <DropdownMenuItem @select="reloadWorkspace()">
                  <PhArrowClockwise class="size-4" aria-hidden="true" /> 刷新侧栏
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem :disabled="!activeTab" @select="outlineOpen = !outlineOpen">
                  <PhListBullets class="size-4" aria-hidden="true" />
                  <span>悬浮大纲</span>
                  <PhCheck v-if="outlineOpen" class="ml-auto size-3.5" aria-hidden="true" />
                </DropdownMenuItem>
                <DropdownMenuItem
                  :disabled="viewMode !== 'typora'"
                  @select="focusMode = !focusMode"
                >
                  <PhTarget class="size-4" aria-hidden="true" />
                  <span>专注模式</span>
                  <PhCheck v-if="focusMode" class="ml-auto size-3.5" aria-hidden="true" />
                </DropdownMenuItem>
                <DropdownMenuItem
                  :disabled="viewMode !== 'typora'"
                  @select="typewriterMode = !typewriterMode"
                >
                  <PhCrosshair class="size-4" aria-hidden="true" />
                  <span>打字机模式</span>
                  <PhCheck v-if="typewriterMode" class="ml-auto size-3.5" aria-hidden="true" />
                </DropdownMenuItem>
                <DropdownMenuItem
                  v-if="codeBlockSummary.total > 0 && viewMode !== 'source'"
                  @select="toggleFoldAllCodeBlocks"
                >
                  <PhArrowsOutLineVertical
                    v-if="allCodeBlocksCollapsed"
                    class="size-4"
                    aria-hidden="true"
                  />
                  <PhArrowsInLineVertical v-else class="size-4" aria-hidden="true" />
                  <span>{{ allCodeBlocksCollapsed ? "展开全部代码块" : "折叠全部代码块" }}</span>
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  class="whitespace-nowrap"
                  :disabled="!activeTab"
                  @select="openFileFind()"
                >
                  <PhMagnifyingGlass class="size-4 shrink-0" aria-hidden="true" />
                  <span>文内查找</span>
                  <span class="ml-auto pl-4 text-xs text-muted-foreground">{{ modPrefix }}F</span>
                </DropdownMenuItem>
                <DropdownMenuItem
                  class="whitespace-nowrap"
                  :disabled="!activeTab"
                  @select="openFileFind(undefined, 0, true, true)"
                >
                  <PhRepeat class="size-4 shrink-0" aria-hidden="true" />
                  <span>查找并替换</span>
                  <span class="ml-auto pl-4 text-xs text-muted-foreground">{{ modPrefix }}H</span>
                </DropdownMenuItem>
                <DropdownMenuItem class="whitespace-nowrap" @select="openGlobalSearch()">
                  <PhMagnifyingGlass class="size-4 shrink-0" aria-hidden="true" />
                  <span>搜索文档</span>
                  <span class="ml-auto pl-4 text-xs text-muted-foreground">{{ modPrefix }}K</span>
                </DropdownMenuItem>
                <DropdownMenuItem
                  class="whitespace-nowrap"
                  @select="openGlobalSearch(undefined, true)"
                >
                  <PhRepeat class="size-4 shrink-0" aria-hidden="true" />
                  <span>全文搜索替换</span>
                  <span class="ml-auto pl-4 text-xs text-muted-foreground"
                    >{{ modShiftPrefix }}H</span
                  >
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  class="whitespace-nowrap"
                  :disabled="!activeTab"
                  @select="saveTabAs()"
                >
                  <PhFloppyDisk class="size-4 shrink-0" aria-hidden="true" />
                  <span>另存为…</span>
                  <span class="ml-auto pl-4 text-xs text-muted-foreground"
                    >{{ modShiftPrefix }}S</span
                  >
                </DropdownMenuItem>
                <DropdownMenuItem
                  :disabled="!activeTab || activeTab.source.kind === 'scratch'"
                  @select="copyActivePath"
                >
                  <PhCopy class="size-4" aria-hidden="true" /> 复制当前路径
                </DropdownMenuItem>
                <DropdownMenuItem :disabled="!activeTab || isLibrary" @select="revealWorkspace()">
                  <PhArrowSquareOut class="size-4" aria-hidden="true" /> 在文件夹中显示
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  :disabled="tabs.length < 2 || !activeTab"
                  @select="closeExcept(new Set([activeId]))"
                >
                  关闭其他标签
                </DropdownMenuItem>
                <DropdownMenuItem :disabled="!tabs.length" @select="closeExcept(new Set())">
                  关闭全部标签
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </div>

        <div class="sol-editor-body">
          <div v-if="!activeTab" class="sol-center-panel">
            <div class="sol-center-icon">
              <PhNote class="size-6 text-muted-foreground" aria-hidden="true" />
            </div>
            <h1 class="text-[15px] font-semibold text-foreground">Markdown</h1>
            <p class="max-w-sm text-[12px] leading-relaxed text-muted-foreground">
              在左侧新建笔记或点击顶部 + 快速记录，也可以添加文件夹按目录浏览
            </p>
            <div class="mt-1 flex flex-wrap justify-center gap-2">
              <Button size="sm" @click="createScratchNote()">新建临时笔记</Button>
              <Button size="sm" variant="secondary" :disabled="busy" @click="addFolder">
                添加文件夹
              </Button>
              <Button size="sm" variant="outline" @click="pickFiles">打开文件</Button>
            </div>
            <div
              class="mt-3 flex flex-wrap justify-center gap-x-4 gap-y-1 text-xs text-muted-foreground"
            >
              <span>{{ modPrefix }}S 保存</span>
              <span>{{ modPrefix }}F 文内查找</span>
              <span>{{ modPrefix }}K 搜索文档</span>
              <span>{{ modPrefix }}W 关闭标签</span>
              <span>{{ modPrefix }}B 切换侧栏</span>
              <span>{{ modPrefix }}E 切换视图</span>
            </div>
          </div>

          <template v-else>
            <div
              v-if="fileFindOpen"
              class="sol-find-bar"
              role="search"
              aria-label="在当前文件中查找与替换"
            >
              <button
                type="button"
                class="sol-find-expand"
                :title="fileReplaceExpanded ? '收起替换' : '展开替换'"
                aria-label="展开或收起替换"
                @click="fileReplaceExpanded = !fileReplaceExpanded"
              >
                <PhCaretRight
                  class="size-3.5 transition-transform"
                  :class="fileReplaceExpanded ? 'rotate-90' : ''"
                  aria-hidden="true"
                />
              </button>
              <div class="sol-find-rows">
                <div class="sol-find-row">
                  <PhMagnifyingGlass
                    class="size-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <input
                    ref="fileFindInputRef"
                    v-model="fileFindQuery"
                    type="text"
                    data-sol-search-input
                    class="sol-find-input"
                    placeholder="查找…"
                    aria-label="查找内容"
                    spellcheck="false"
                    @keydown.enter.prevent="stepFileFind($event.shiftKey ? -1 : 1)"
                    @keydown.escape.prevent="closeFileFind"
                  />
                  <span class="sol-find-count">
                    <template v-if="!fileFindQuery"></template>
                    <template v-else-if="fileFindCount > 0">
                      {{ fileFindIndex + 1 }} / {{ fileFindCount }}
                    </template>
                    <template v-else>无结果</template>
                  </span>
                  <button
                    type="button"
                    class="sol-search-tool"
                    :class="{ 'is-active': fileFindCaseSensitive }"
                    :aria-pressed="fileFindCaseSensitive"
                    title="区分大小写"
                    aria-label="区分大小写"
                    @click="fileFindCaseSensitive = !fileFindCaseSensitive"
                  >
                    Aa
                  </button>
                  <button
                    type="button"
                    class="sol-search-tool"
                    title="上一个 (Shift+Enter)"
                    aria-label="上一个匹配"
                    :disabled="!fileFindCount"
                    @click="stepFileFind(-1)"
                  >
                    <PhArrowUp class="size-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="sol-search-tool"
                    title="下一个 (Enter)"
                    aria-label="下一个匹配"
                    :disabled="!fileFindCount"
                    @click="stepFileFind(1)"
                  >
                    <PhArrowDown class="size-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="sol-search-tool"
                    title="关闭 (Esc)"
                    aria-label="关闭查找"
                    @click="closeFileFind"
                  >
                    <PhX class="size-3.5" aria-hidden="true" />
                  </button>
                </div>

                <div v-if="fileReplaceExpanded" class="sol-find-row">
                  <PhRepeat class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <input
                    ref="fileReplaceInputRef"
                    v-model="fileReplaceQuery"
                    type="text"
                    class="sol-find-input"
                    placeholder="替换为…"
                    aria-label="替换内容"
                    spellcheck="false"
                    @keydown.enter.prevent="
                      $event.metaKey || $event.ctrlKey
                        ? replaceFileFindAll()
                        : replaceFileFindNext()
                    "
                    @keydown.escape.prevent="closeFileFind"
                  />
                  <button
                    type="button"
                    class="sol-search-tool"
                    :title="viewMode === 'reading' ? '阅读模式下不可替换' : '替换当前项 (Enter)'"
                    aria-label="替换当前项"
                    :disabled="!fileFindCount || viewMode === 'reading'"
                    @click="replaceFileFindNext"
                  >
                    <PhArrowsClockwise class="size-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="sol-search-tool"
                    :title="
                      viewMode === 'reading' ? '阅读模式下不可替换' : '全部替换 (⌘/Ctrl+Enter)'
                    "
                    aria-label="全部替换"
                    :disabled="!fileFindCount || viewMode === 'reading'"
                    @click="replaceFileFindAll"
                  >
                    <PhRepeat class="size-3.5" aria-hidden="true" />
                  </button>
                </div>
              </div>
            </div>

            <div
              v-if="outlineOpen"
              class="sol-outline-float"
              :class="{ 'is-below-find': fileFindOpen }"
              role="complementary"
              aria-label="文档大纲"
            >
              <div class="sol-outline-head">
                <div class="flex items-center gap-1.5 text-xs font-medium text-foreground">
                  <PhListBullets class="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <span>大纲</span>
                  <span class="text-[11px] font-normal text-muted-foreground tabular-nums">
                    {{ outline.length }}
                  </span>
                </div>
                <button
                  type="button"
                  class="sol-search-tool"
                  title="关闭大纲 (Esc)"
                  aria-label="关闭大纲"
                  @click="outlineOpen = false"
                >
                  <PhX class="size-3.5" aria-hidden="true" />
                </button>
              </div>
              <div class="sol-outline-search">
                <PhMagnifyingGlass
                  class="size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <input
                  ref="outlineFilterRef"
                  v-model="outlineFilter"
                  type="text"
                  data-sol-search-input
                  class="sol-outline-search-input"
                  placeholder="筛选标题…"
                  spellcheck="false"
                  @keydown.escape.prevent.stop="outlineOpen = false"
                />
              </div>
              <ScrollArea class="min-h-0 flex-auto">
                <div class="sol-outline-list">
                  <button
                    v-for="(item, index) in filteredOutline"
                    :key="`${item.line}-${index}`"
                    type="button"
                    class="sol-outline-item"
                    :style="{ paddingLeft: `${8 + (item.level - 1) * 12}px` }"
                    :title="`${item.text} (第 ${item.line + 1} 行)`"
                    @click="jumpToHeading(item.line)"
                  >
                    <span class="sol-outline-badge">H{{ item.level }}</span>
                    <span class="min-w-0 flex-1 truncate">{{ item.text }}</span>
                    <span class="sol-outline-line">{{ item.line + 1 }}</span>
                  </button>
                  <div v-if="!filteredOutline.length" class="sol-outline-empty">
                    {{ outline.length ? "无匹配标题" : "当前文档没有标题" }}
                  </div>
                </div>
              </ScrollArea>
            </div>
            <ScrollArea
              v-if="viewMode !== 'source'"
              ref="docScrollRef"
              class="min-h-0 min-w-0 flex-1"
              @scroll.capture="rememberDocScroll"
            >
              <div
                ref="docContentRef"
                class="sol-doc"
                :class="{ 'is-reading': viewMode === 'reading' }"
                @click="onDocBackgroundClick"
              >
                <BlockEditor
                  v-if="viewMode === 'typora'"
                  ref="editorRef"
                  :doc-key="activeTab.id"
                  :markdown="activeTab.content"
                  :focus-mode="focusMode"
                  :typewriter-mode="typewriterMode"
                  @update="updateLive"
                  @open-link="onLiveLink"
                  @menu="openBlockMenu"
                  @search-count="onEditorSearchCount"
                  @code-blocks-change="onCodeBlocksChange"
                />
                <article
                  v-else
                  class="sol-markdown sol-preview"
                  @click="onPreviewClick"
                  v-html="previewHtml"
                ></article>
              </div>
            </ScrollArea>
            <div v-else class="flex min-h-0 flex-1">
              <textarea
                ref="sourceRef"
                class="sol-editor"
                :value="activeTab.content"
                spellcheck="false"
                wrap="soft"
                aria-label="Markdown 源码"
                @input="onSourceInput"
                @keydown="onSourceKeydown"
                @paste="onSourcePaste"
                @click="updateCursor"
                @keyup="updateCursor"
              ></textarea>
            </div>
          </template>
        </div>
      </main>
    </div>

    <footer class="sol-statusbar">
      <div class="sol-status-left">
        <span class="truncate" :title="activeTab?.pathLabel ?? ''">
          {{ activeTab?.pathLabel ?? "就绪" }}
        </span>
        <span
          v-if="activeTab && activeTab.status === 'error'"
          class="shrink-0 text-destructive"
          :title="activeTab.error"
        >
          ● 保存失败
        </span>
        <span
          v-else-if="
            activeTab &&
            activeTab.source.kind !== 'scratch' &&
            activeTab.content !== activeTab.savedContent
          "
          class="shrink-0 text-foreground"
        >
          ● 未保存
        </span>
        <span v-else-if="activeTab" class="shrink-0 opacity-75">
          {{ saveLabel }}
        </span>
      </div>

      <div class="sol-status-right">
        <template v-if="activeTab">
          <span class="tabular-nums">{{ stats.lines }} 行</span>
          <span class="tabular-nums">{{ stats.words }} 字</span>
        </template>
        <span v-if="activeTab && viewMode === 'source'" class="tabular-nums">
          行 {{ cursor.line }}, 列 {{ cursor.column }}
        </span>
        <button
          type="button"
          class="sol-status-btn"
          title="切换自动保存（同步写入插件配置）"
          @click="toggleAutoSave"
        >
          自动保存: {{ autoSave ? "开" : "关" }}
        </button>
        <span class="opacity-80">UTF-8</span>
      </div>
    </footer>

    <Dialog
      :open="dialog !== null"
      @update:open="
        (open) => {
          if (!open) closeDialog();
        }
      "
    >
      <DialogContent v-if="dialog" class="sm:max-w-[380px]">
        <DialogHeader class="gap-1">
          <DialogTitle class="text-[14px]">{{ dialog.title }}</DialogTitle>
          <DialogDescription class="text-xs">{{ dialog.hint }}</DialogDescription>
        </DialogHeader>
        <Input
          v-model="dialog.value"
          class="sol-dialog-input h-9 text-[13px]"
          :placeholder="
            dialog.kind === 'file'
              ? '文件名（例如 notes.md）'
              : dialog.kind === 'folder'
                ? '文件夹名（例如 guides、assets）'
                : dialog.kind === 'note' || dialog.kind === 'save-scratch'
                  ? '名称（留空自动命名为「新笔记」）'
                  : '名称（留空自动命名为「新分组」）'
          "
          spellcheck="false"
          @keydown.enter.prevent="submitDialog"
        />
        <p v-if="dialogError" class="text-xs leading-relaxed text-destructive">
          {{ dialogError }}
        </p>
        <DialogFooter>
          <Button
            v-if="dialog.kind === 'save-scratch'"
            variant="ghost"
            size="sm"
            class="mr-auto"
            :disabled="dialogBusy"
            @click="saveScratchToDisk"
          >
            另存到本地…
          </Button>
          <Button variant="outline" size="sm" :disabled="dialogBusy" @click="closeDialog">
            取消
          </Button>
          <Button size="sm" :disabled="dialogBusy" @click="submitDialog">
            {{ dialogConfirmLabel }}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <div
      v-if="blockMenu"
      class="sol-context-menu"
      :style="{ left: `${blockMenu.x}px`, top: `${blockMenu.y}px` }"
      role="menu"
      @pointerdown.stop
    >
      <template v-for="(item, index) in blockMenuItems" :key="`${item.label}-${index}`">
        <div v-if="item.divider" class="sol-context-divider"></div>
        <button
          v-else
          type="button"
          class="sol-context-item"
          :class="{ 'is-danger': item.danger }"
          role="menuitem"
          :disabled="item.disabled"
          @click="runMenuItem(item)"
        >
          <component :is="item.icon" class="size-3.5" aria-hidden="true" />
          <span>{{ item.label }}</span>
        </button>
      </template>
    </div>

    <div
      v-if="draggingNode && dragPoint"
      class="sol-drag-ghost"
      :style="{ left: `${dragPoint.x + 12}px`, top: `${dragPoint.y + 8}px` }"
    >
      <PhFolder v-if="draggingNode.kind === 'directory'" class="size-3.5" aria-hidden="true" />
      <PhNote v-else class="size-3.5" aria-hidden="true" />
      <span class="truncate">{{ draggingNode.name }}</span>
    </div>

    <div
      v-if="tabMenu"
      class="sol-context-menu"
      :style="{ left: `${tabMenu.x}px`, top: `${tabMenu.y}px` }"
      role="menu"
      @pointerdown.stop
    >
      <template
        v-for="(item, index) in tabMenuItems"
        :key="`${item.divider ? 'd' : item.label}-${index}`"
      >
        <div v-if="item.divider" class="sol-context-divider"></div>
        <button
          v-else
          type="button"
          class="sol-context-item"
          :class="{ 'is-danger': item.danger }"
          role="menuitem"
          :disabled="item.disabled"
          @click="runMenuItem(item)"
        >
          <component :is="item.icon" class="size-3.5" aria-hidden="true" />
          <span>{{ item.label }}</span>
        </button>
      </template>
    </div>

    <div
      v-if="globalSearchOpen"
      class="sol-docsearch-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="全文搜索与替换"
      @pointerdown.self="closeGlobalSearch"
    >
      <div class="sol-docsearch-modal" @pointerdown.stop>
        <div class="sol-docsearch-header">
          <button
            type="button"
            class="sol-find-expand"
            :title="globalReplaceExpanded ? '收起替换' : '展开全文替换'"
            aria-label="展开或收起全文替换"
            @click="toggleGlobalReplaceBar"
          >
            <PhCaretRight
              class="size-3.5 transition-transform"
              :class="globalReplaceExpanded ? 'rotate-90' : ''"
              aria-hidden="true"
            />
          </button>
          <input
            ref="globalSearchInputRef"
            v-model="globalSearchQuery"
            type="text"
            data-sol-search-input
            class="sol-docsearch-input"
            :class="{ 'text-destructive': globalSearchInvalidRegex }"
            placeholder="搜索笔记、文件名或正文内容…"
            aria-label="搜索文档"
            spellcheck="false"
            @keydown.down.prevent="stepGlobalSearch(1)"
            @keydown.up.prevent="stepGlobalSearch(-1)"
            @keydown.enter.prevent="confirmGlobalSearch"
            @keydown.escape.prevent="closeGlobalSearch"
          />
          <button
            v-if="globalSearchQuery"
            type="button"
            class="sol-search-tool"
            title="清空"
            aria-label="清空搜索"
            @click="globalSearchQuery = ''"
          >
            <PhX class="size-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="sol-search-tool"
            :class="{ 'is-active': globalSearchCaseSensitive }"
            :aria-pressed="globalSearchCaseSensitive"
            title="区分大小写"
            aria-label="区分大小写"
            @click="globalSearchCaseSensitive = !globalSearchCaseSensitive"
          >
            Aa
          </button>
          <button
            type="button"
            class="sol-search-tool"
            :class="{ 'is-active': globalSearchWholeWord }"
            :aria-pressed="globalSearchWholeWord"
            title="全词匹配"
            aria-label="全词匹配"
            @click="globalSearchWholeWord = !globalSearchWholeWord"
          >
            W
          </button>
          <button
            type="button"
            class="sol-search-tool"
            :class="{ 'is-active': globalSearchRegexp }"
            :aria-pressed="globalSearchRegexp"
            title="使用正则表达式"
            aria-label="使用正则表达式"
            @click="globalSearchRegexp = !globalSearchRegexp"
          >
            .*
          </button>
          <div
            v-if="workspaces.length > 1"
            class="inline-flex shrink-0 items-center gap-0.5 rounded-md border border-border bg-muted/40 p-0.5"
            role="group"
            aria-label="搜索范围"
          >
            <button
              type="button"
              class="sol-scope-btn"
              :class="{ 'is-active': globalSearchScope === 'active' }"
              @click="globalSearchScope = 'active'"
            >
              当前
            </button>
            <button
              type="button"
              class="sol-scope-btn"
              :class="{ 'is-active': globalSearchScope === 'all' }"
              @click="globalSearchScope = 'all'"
            >
              全部
            </button>
          </div>
          <button
            type="button"
            class="sol-docsearch-esc"
            title="关闭 (Esc)"
            aria-label="关闭搜索弹窗"
            @click="closeGlobalSearch"
          >
            Esc
          </button>
        </div>

        <div v-if="globalReplaceExpanded" class="sol-docsearch-replace-bar">
          <PhRepeat class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
          <input
            ref="globalReplaceInputRef"
            v-model="globalReplaceQuery"
            type="text"
            class="sol-docsearch-replace-input"
            placeholder="替换为…（回车执行全部替换）"
            aria-label="全文替换为"
            spellcheck="false"
            @keydown.enter.prevent="replaceGlobalAll"
            @keydown.escape.prevent="closeGlobalSearch"
          />
          <button
            type="button"
            class="sol-docsearch-replace-btn"
            :disabled="
              !globalSearchQuery || !globalMatchTotal || globalSearchInvalidRegex || globalReplacing
            "
            @click="replaceGlobalAll"
          >
            {{ globalReplacing ? "替换中…" : "全部替换" }}
          </button>
        </div>

        <ScrollArea class="min-h-0 flex-auto">
          <div ref="globalSearchBodyRef" class="sol-docsearch-body">
            <div v-if="!globalSearchQuery" class="sol-docsearch-empty">
              <PhMagnifyingGlass class="size-6 opacity-40" aria-hidden="true" />
              <p class="text-[13px] font-medium text-foreground">
                搜索{{
                  globalSearchScope === "all" && workspaces.length > 1
                    ? "全部工作区"
                    : `「${activeWorkspace?.name ?? "我的笔记"}」`
                }}
              </p>
              <p class="text-[12px] text-muted-foreground">
                输入关键词检索 Markdown 文件名与正文内容，点击左侧箭头可展开全文替换
              </p>
            </div>
            <div v-else-if="globalSearchInvalidRegex" class="sol-docsearch-empty">
              <p class="text-[13px] font-medium text-destructive">正则表达式语法无效</p>
              <p class="text-[12px] text-muted-foreground">请检查表达式语法或关闭正则模式</p>
            </div>
            <div
              v-else-if="globalSearchBusy && !globalSearchResults.length"
              class="sol-docsearch-empty"
            >
              <p class="text-[12.5px] text-muted-foreground">正在搜索…</p>
            </div>
            <div v-else-if="!globalSearchResults.length" class="sol-docsearch-empty">
              <p class="text-[13px] font-medium text-foreground">没有找到匹配结果</p>
              <p class="text-[12px] text-muted-foreground">
                换个关键词试试，或切换大小写 / 搜索范围
              </p>
            </div>
            <div v-else class="sol-docsearch-list">
              <div
                v-for="result in globalSearchResults"
                :key="result.id"
                class="sol-docsearch-group"
              >
                <template v-if="result.matches.length">
                  <div class="sol-docsearch-group-row">
                    <button
                      type="button"
                      class="sol-docsearch-group-header"
                      :title="result.seed.pathLabel"
                      @click="openGlobalResult(result)"
                    >
                      <PhNote
                        v-if="result.workspaceKind !== 'folder'"
                        class="size-3.5 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <PhFileText
                        v-else
                        class="size-3.5 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <span class="min-w-0 truncate font-medium text-foreground">
                        <template
                          v-for="(seg, sIdx) in splitHighlightSegments(
                            result.name,
                            globalSearchQuery,
                            globalSearchCaseSensitive,
                          )"
                          :key="sIdx"
                        >
                          <mark v-if="seg.matched" class="sol-search-mark">{{ seg.text }}</mark>
                          <template v-else>{{ seg.text }}</template>
                        </template>
                      </span>
                      <span
                        v-if="
                          result.displayDir ||
                          (globalSearchScope === 'all' && workspaces.length > 1)
                        "
                        class="min-w-0 flex-1 truncate text-left text-[11px] text-muted-foreground"
                      >
                        <template
                          v-if="
                            result.workspaceKind !== 'scratch' &&
                            globalSearchScope === 'all' &&
                            workspaces.length > 1
                          "
                        >
                          {{ result.workspaceName
                          }}<template v-if="result.displayDir"> / {{ result.displayDir }}</template>
                        </template>
                        <template v-else>{{ result.displayDir }}</template>
                      </span>
                      <span class="sol-global-badge ml-auto">{{ result.matches.length }}</span>
                    </button>
                    <button
                      v-if="globalReplaceExpanded"
                      type="button"
                      class="sol-docsearch-inline-action"
                      :disabled="globalReplacing"
                      title="替换此文档中的全部匹配"
                      @click.stop="replaceGlobalFile(result)"
                    >
                      <PhRepeat class="size-3" aria-hidden="true" />
                      <span>替换此文件</span>
                    </button>
                  </div>
                  <div class="sol-docsearch-hits">
                    <div
                      v-for="match in result.matches"
                      :key="`${result.id}:${match.start}`"
                      class="sol-docsearch-hit-row"
                      :class="{
                        'is-active':
                          globalSearchIndexMap.get(`${result.id}:${match.start}`) ===
                          globalSearchActiveIndex,
                      }"
                      @mouseenter="
                        globalSearchActiveIndex =
                          globalSearchIndexMap.get(`${result.id}:${match.start}`) ?? 0
                      "
                    >
                      <button
                        type="button"
                        class="sol-docsearch-hit"
                        :data-search-index="globalSearchIndexMap.get(`${result.id}:${match.start}`)"
                        @click="openGlobalResult(result, match)"
                      >
                        <span class="sol-global-lineno">{{ match.line + 1 }}</span>
                        <span class="min-w-0 flex-1 truncate text-left">
                          <span>{{ match.snippet.before }}</span
                          ><mark
                            class="sol-search-mark"
                            :class="{ 'is-replaced': globalReplaceExpanded }"
                            >{{ match.snippet.match }}</mark
                          ><span v-if="globalReplaceExpanded" class="sol-replace-preview">{{
                            globalReplaceQuery
                          }}</span
                          ><span>{{ match.snippet.after }}</span>
                        </span>
                      </button>
                      <button
                        v-if="globalReplaceExpanded"
                        type="button"
                        class="sol-docsearch-hit-replace"
                        :disabled="globalReplacing"
                        title="仅替换这一处"
                        aria-label="仅替换这一处"
                        @click.stop="replaceGlobalHit(result, match)"
                      >
                        <PhArrowsClockwise class="size-3" aria-hidden="true" />
                      </button>
                    </div>
                  </div>
                </template>

                <button
                  v-else
                  type="button"
                  class="sol-docsearch-hit sol-docsearch-file-only"
                  :class="{
                    'is-active':
                      globalSearchIndexMap.get(`${result.id}:file`) === globalSearchActiveIndex,
                  }"
                  :data-search-index="globalSearchIndexMap.get(`${result.id}:file`)"
                  :title="result.seed.pathLabel"
                  @mouseenter="
                    globalSearchActiveIndex = globalSearchIndexMap.get(`${result.id}:file`) ?? 0
                  "
                  @click="openGlobalResult(result)"
                >
                  <PhNote
                    v-if="result.workspaceKind !== 'folder'"
                    class="size-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <PhFileText
                    v-else
                    class="size-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <span class="min-w-0 truncate font-medium text-foreground">
                    <template
                      v-for="(seg, sIdx) in splitHighlightSegments(
                        result.name,
                        globalSearchQuery,
                        globalSearchCaseSensitive,
                      )"
                      :key="sIdx"
                    >
                      <mark v-if="seg.matched" class="sol-search-mark">{{ seg.text }}</mark>
                      <template v-else>{{ seg.text }}</template>
                    </template>
                  </span>
                  <span
                    v-if="
                      result.displayDir || (globalSearchScope === 'all' && workspaces.length > 1)
                    "
                    class="min-w-0 flex-1 truncate text-left text-[11px] text-muted-foreground"
                  >
                    <template
                      v-if="
                        result.workspaceKind !== 'scratch' &&
                        globalSearchScope === 'all' &&
                        workspaces.length > 1
                      "
                    >
                      {{ result.workspaceName
                      }}<template v-if="result.displayDir"> / {{ result.displayDir }}</template>
                    </template>
                    <template v-else>{{ result.displayDir }}</template>
                  </span>
                </button>
              </div>
            </div>
          </div>
        </ScrollArea>

        <div class="sol-docsearch-footer">
          <div class="flex items-center gap-3">
            <span><kbd class="sol-kbd">↑↓</kbd> 选择</span>
            <span><kbd class="sol-kbd">Enter</kbd> 打开</span>
            <span><kbd class="sol-kbd">Esc</kbd> 关闭</span>
          </div>
          <span v-if="globalSearchQuery && !globalSearchBusy && globalSearchResults.length">
            {{ globalSearchResults.length }} 个文件<template v-if="globalMatchTotal">
              · {{ globalMatchTotal }} 处匹配</template
            >
          </span>
        </div>
      </div>
    </div>

    <div
      v-if="treeMenu"
      class="sol-context-menu"
      :style="{ left: `${treeMenu.x}px`, top: `${treeMenu.y}px` }"
      role="menu"
      @pointerdown.stop
    >
      <template
        v-for="(item, index) in treeMenuItems"
        :key="`${item.divider ? 'd' : item.label}-${index}`"
      >
        <div v-if="item.divider" class="sol-context-divider"></div>
        <button
          v-else
          type="button"
          class="sol-context-item"
          :class="{ 'is-danger': item.danger }"
          role="menuitem"
          :disabled="item.disabled"
          @click="runMenuItem(item)"
        >
          <component :is="item.icon" class="size-3.5" aria-hidden="true" />
          <span>{{ item.label }}</span>
        </button>
      </template>
    </div>
  </div>
</template>
