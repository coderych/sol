<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { SolError, sol, type InvocationContext, type ProcessEntry } from "@sol/sdk";
import {
  Button,
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  ScrollArea,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@sol/ui";
import {
  PhAppWindow,
  PhArrowClockwise,
  PhArrowsDownUp,
  PhCaretDown,
  PhCaretUp,
  PhCheck,
  PhCircleNotch,
  PhCopy,
  PhLightning,
  PhPower,
  PhWarning,
  PhX,
} from "@phosphor-icons/vue";
import {
  PROTECTED_PROCESS_MESSAGE,
  extractFilterQuery,
  formatMemory,
  formatStartedAt,
  matchesProcess,
  normalizeAutoRefresh,
  parseQuery,
  parseStartedAt,
  portSummary,
  processKey,
  terminationHint,
} from "./lib/process";

type TerminationMode = "graceful" | "force";
type KillSettings = { autoRefreshSeconds?: number };

interface TerminationFailure {
  key: string;
  entry: ProcessEntry;
  mode: TerminationMode;
  reason: string;
  manualCommand: string;
  shell: "powershell" | "posix";
}

interface InvocationBinding {
  invocationId: string;
  signal: AbortSignal;
}

const context = ref<InvocationContext | null>(null);
const entries = ref<ProcessEntry[]>([]);
const queryText = ref("");
const loading = ref(true);
const refreshing = ref(false);
const lastRefreshedAt = ref<Date | null>(null);
const selectedKey = ref<string | null>(null);
const busyKey = ref<string | null>(null);
const killOpen = ref(false);
const iconUrls = ref<Record<string, string>>({});
const ICON_LIMIT = 200;
const ICON_CONCURRENCY = 6;
const iconLeases = new Map<string, { release: () => void }>();
const pendingIcons = new Set<string>();
const failedIcons = new Set<string>();
const failure = ref<TerminationFailure | null>(null);
const autoRefreshSeconds = ref(5);
const visible = ref(true);
const copying = ref(false);
const copyStatus = ref<"idle" | "copied" | "failed">("idle");
const copiedPidKey = ref<string | null>(null);
const root = ref<HTMLElement | null>(null);
type SortKey = "name" | "pid" | "memory" | "ports" | "startedAt";
const sortKey = ref<SortKey>("name");
const sortDir = ref<1 | -1>(1);
type FilterMode = "all" | "active" | "protected";
const filterMode = ref<FilterMode>("all");
const filterTabs: { id: FilterMode; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "active", label: "可结束" },
  { id: "protected", label: "受保护" },
];
function cycleFilterTab(delta: number): void {
  const index = filterTabs.findIndex((tab) => tab.id === filterMode.value);
  filterMode.value = filterTabs[(index + delta + filterTabs.length) % filterTabs.length]!.id;
}

const parsedQuery = computed(() => parseQuery(queryText.value));
function minPort(entry: ProcessEntry): number {
  return entry.ports.length ? Math.min(...entry.ports.map((item) => item.port)) : 0;
}
function startedValue(entry: ProcessEntry): number {
  return parseStartedAt(entry.startedAt)?.getTime() ?? 0;
}
const displayedRows = computed(() => {
  const list = entries.value.filter(
    (entry) =>
      matchesProcess(entry, parsedQuery.value) &&
      (filterMode.value === "all" ||
        (filterMode.value === "active" ? entry.terminationAllowed : !entry.terminationAllowed)),
  );
  list.sort((left, right) => {
    let result = 0;
    if (sortKey.value === "pid") result = left.pid - right.pid;
    else if (sortKey.value === "memory") {
      result = (left.memoryBytes ?? 0) - (right.memoryBytes ?? 0);
    } else if (sortKey.value === "ports") result = minPort(left) - minPort(right);
    else if (sortKey.value === "startedAt") result = startedValue(left) - startedValue(right);
    else result = left.name.localeCompare(right.name, "zh-CN", { sensitivity: "base" });
    if (result === 0) result = left.pid - right.pid;
    return result * sortDir.value;
  });
  return list;
});
function toggleSort(key: SortKey): void {
  if (sortKey.value === key) {
    sortDir.value = sortDir.value === 1 ? -1 : 1;
    return;
  }
  sortKey.value = key;
  sortDir.value = key === "name" ? 1 : -1;
}
const portDataUnavailable = computed(
  () =>
    parsedQuery.value.text !== undefined && entries.value.some((entry) => !entry.portsAvailable),
);
const selectedEntry = computed(() => {
  const list = displayedRows.value;
  if (!list.length) return null;
  return list.find((entry) => processKey(entry) === selectedKey.value) ?? list[0]!;
});
const lastRefreshedLabel = computed(() =>
  lastRefreshedAt.value
    ? lastRefreshedAt.value.toLocaleTimeString("zh-CN", { hour12: false })
    : "尚未刷新",
);
const countLabel = computed(() =>
  entries.value.length === displayedRows.value.length
    ? `共 ${displayedRows.value.length} 个进程`
    : `匹配 ${displayedRows.value.length} / 已加载 ${entries.value.length} 个进程`,
);
const failureTitle = computed(() => {
  if (!failure.value) return "";
  return failure.value.mode === "force" ? "强制结束仍失败" : "无法正常结束";
});
const copyLabel = computed(() => {
  if (copying.value) return "复制中...";
  if (copyStatus.value === "copied") return "已复制";
  if (copyStatus.value === "failed") return "复制失败";
  return "复制命令";
});

let refreshTimer: ReturnType<typeof setInterval> | undefined;
let copyTimer: ReturnType<typeof setTimeout> | undefined;
let pidCopyTimer: ReturnType<typeof setTimeout> | undefined;
let pendingRefresh = false;
let sessionReady = false;
let disposed = false;

function errorMessage(cause: unknown): string {
  if (cause instanceof Error) return cause.message || cause.name;
  return String(cause);
}

function notify(message: string, tone: "info" | "success" | "error" = "error"): void {
  if (disposed) return;
  void sol.ui.toast({ message, tone }).catch(() => {});
}

function applyAutoRefresh(value: unknown): void {
  if (disposed) return;
  const seconds = normalizeAutoRefresh(value);
  autoRefreshSeconds.value = seconds;
  if (refreshTimer) clearInterval(refreshTimer);
  refreshTimer = undefined;
  if (seconds > 0) {
    refreshTimer = setInterval(() => {
      if (visible.value) void refresh();
    }, seconds * 1_000);
  }
}

async function loadSettings(): Promise<void> {
  try {
    const snapshot = await sol.settings.get<KillSettings>();
    if (!disposed) applyAutoRefresh(snapshot.values.autoRefreshSeconds);
  } catch {
    if (!disposed) applyAutoRefresh(autoRefreshSeconds.value);
  }
}

async function refresh(): Promise<void> {
  if (disposed) return;
  if (refreshing.value) {
    pendingRefresh = true;
    return;
  }
  refreshing.value = true;
  try {
    const list = await sol.process.list({});
    if (disposed) return;
    entries.value = list;
    reconcileIcons();
    lastRefreshedAt.value = new Date();
  } catch (cause) {
    if (disposed) return;
    notify(`读取进程失败：${errorMessage(cause)}`);
  } finally {
    if (!disposed) {
      loading.value = false;
      refreshing.value = false;
      if (pendingRefresh) {
        pendingRefresh = false;
        void refresh();
      }
    }
  }
}

function clearFilter(): void {
  if (!queryText.value) return;
  queryText.value = "";
  applySubInput("");
}

function isSelected(entry: ProcessEntry): boolean {
  return selectedEntry.value !== null && processKey(entry) === processKey(selectedEntry.value);
}

function scrollToProcess(entry: ProcessEntry): void {
  const key = processKey(entry).replace(/["\\]/g, "\\$&");
  root.value
    ?.querySelector<HTMLElement>(`[data-process-key="${key}"]`)
    ?.scrollIntoView({ block: "nearest" });
}

function moveSelection(delta: number): void {
  const list = displayedRows.value;
  if (!list.length) return;
  const current = selectedEntry.value;
  const index = current ? list.findIndex((entry) => processKey(entry) === processKey(current)) : -1;
  const nextIndex = Math.min(list.length - 1, Math.max(0, (index < 0 ? 0 : index) + delta));
  const next = list[nextIndex]!;
  selectedKey.value = processKey(next);
  void nextTick(() => scrollToProcess(next));
}

function applySubInput(value: string, focusHeader = false): void {
  void sol.ui
    .setSubInput({ value, placeholder: "输入进程名或端口，例如 chrome、3000", focusHeader })
    .catch(() => {});
}

function focusHeaderInput(): void {
  if (killOpen.value || failure.value) return;
  applySubInput(queryText.value, true);
}

async function resolveProcessIcon(key: string, entry: ProcessEntry): Promise<void> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      const asset = await sol.icons.resolve({
        source: {
          kind: "process",
          process: { pid: entry.pid, startedAt: entry.startedAt },
        },
        size: 32,
      });
      const url = await sol.assets.getUrl(asset.assetId);
      if (disposed || !entries.value.some((candidate) => processKey(candidate) === key)) {
        url.release();
        return;
      }
      iconLeases.set(key, { release: url.release });
      iconUrls.value = { ...iconUrls.value, [key]: url.url };
      return;
    } catch {
      if (attempt === 0 && !disposed) {
        await new Promise((resolve) => setTimeout(resolve, 120));
      }
    }
  }
  if (!disposed) failedIcons.add(key);
}

function reconcileIcons(): void {
  if (disposed) return;
  const wanted = new Map(
    entries.value.slice(0, ICON_LIMIT).map((entry) => [processKey(entry), entry]),
  );
  for (const key of failedIcons) {
    if (!wanted.has(key)) failedIcons.delete(key);
  }
  for (const [key, lease] of iconLeases) {
    if (wanted.has(key)) continue;
    lease.release();
    iconLeases.delete(key);
    const next = { ...iconUrls.value };
    delete next[key];
    iconUrls.value = next;
  }
  const queue: [string, ProcessEntry][] = [];
  for (const [key, entry] of wanted) {
    if (
      iconLeases.has(key) ||
      pendingIcons.has(key) ||
      failedIcons.has(key) ||
      iconUrls.value[key]
    ) {
      continue;
    }
    pendingIcons.add(key);
    queue.push([key, entry]);
  }
  let cursor = 0;
  const workerCount = Math.min(ICON_CONCURRENCY, queue.length);
  for (let worker = 0; worker < workerCount; worker += 1) {
    void (async () => {
      while (!disposed && cursor < queue.length) {
        const item = queue[cursor++];
        if (!item) break;
        const [key, entry] = item;
        try {
          await resolveProcessIcon(key, entry);
        } finally {
          pendingIcons.delete(key);
        }
      }
    })();
  }
}

async function promptTerminate(
  entry: ProcessEntry,
  mode: TerminationMode = "graceful",
): Promise<void> {
  if (failure.value || killOpen.value) return;
  selectedKey.value = processKey(entry);
  if (!context.value) {
    notify("尚未获得调用上下文，请稍候再试");
    focusHeaderInput();
    return;
  }
  if (busyKey.value) return;
  if (!entry.terminationAllowed) {
    notify(terminationHint(entry) ?? PROTECTED_PROCESS_MESSAGE);
    focusHeaderInput();
    return;
  }
  const force = mode === "force";
  killOpen.value = true;
  let confirmed = false;
  try {
    confirmed = await sol.ui.confirm({
      title: force ? "强制结束进程" : "结束进程",
      message: force
        ? `确定立即强制结束 ${entry.name}（PID ${entry.pid}）吗？未保存的数据可能会丢失。`
        : `确定结束 ${entry.name}（PID ${entry.pid}）吗？会先尝试正常关闭。`,
      tone: "destructive",
      confirmLabel: force ? "强制结束" : "结束进程",
      cancelLabel: "取消",
    });
  } catch (cause) {
    if (!(cause instanceof SolError && cause.code === "CANCELLED")) {
      notify(`无法打开确认弹窗：${errorMessage(cause)}`);
    }
    confirmed = false;
  } finally {
    killOpen.value = false;
  }
  if (!confirmed) {
    focusHeaderInput();
    return;
  }
  const latest = context.value;
  if (!latest || disposed) {
    focusHeaderInput();
    return;
  }
  await runTerminate({ invocationId: latest.invocationId, signal: latest.signal }, entry, mode);
}

async function runTerminate(
  binding: InvocationBinding,
  entry: ProcessEntry,
  mode: TerminationMode,
): Promise<void> {
  busyKey.value = processKey(entry);
  try {
    const result = await sol.process.terminate(
      { pid: entry.pid, startedAt: entry.startedAt },
      mode,
      { invocationId: binding.invocationId, signal: binding.signal },
    );
    if (disposed) return;
    if (result.terminated) {
      if (failure.value?.key === processKey(entry)) dismissFailure();
      notify(mode === "force" ? `已强制结束 ${entry.name}` : `已结束 ${entry.name}`, "success");
      void refresh();
    } else {
      failure.value = {
        key: processKey(entry),
        entry,
        mode,
        reason: result.reason,
        manualCommand: result.manualCommand,
        shell: result.shell,
      };
      copyStatus.value = "idle";
      if (copyTimer) {
        clearTimeout(copyTimer);
        copyTimer = undefined;
      }
    }
  } catch (cause) {
    if (disposed) return;
    notify(`结束失败：${errorMessage(cause)}`);
    void refresh();
  } finally {
    if (!disposed) busyKey.value = null;
    focusHeaderInput();
  }
}

function forceTerminate(): void {
  const current = failure.value;
  const latest = context.value;
  if (!current || !latest || busyKey.value) return;
  void runTerminate(
    { invocationId: latest.invocationId, signal: latest.signal },
    current.entry,
    "force",
  );
}

function dismissFailure(): void {
  failure.value = null;
  copyStatus.value = "idle";
  if (copyTimer) {
    clearTimeout(copyTimer);
    copyTimer = undefined;
  }
  focusHeaderInput();
}

function closeFailurePrompt(open: boolean): void {
  if (!open) dismissFailure();
}

async function copyPid(entry: ProcessEntry): Promise<void> {
  const ctx = context.value;
  selectedKey.value = processKey(entry);
  if (!ctx) {
    notify("尚未获得调用上下文，无法复制");
    focusHeaderInput();
    return;
  }
  const key = processKey(entry);
  try {
    await sol.clipboard.writeText(String(entry.pid), {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
    if (disposed) return;
    copiedPidKey.value = key;
    if (pidCopyTimer) clearTimeout(pidCopyTimer);
    pidCopyTimer = setTimeout(() => {
      if (copiedPidKey.value === key) copiedPidKey.value = null;
      pidCopyTimer = undefined;
    }, 1_500);
    notify(`已复制 PID ${entry.pid}`, "success");
  } catch (cause) {
    if (disposed) return;
    notify(`复制 PID 失败：${errorMessage(cause)}`);
  } finally {
    focusHeaderInput();
  }
}

async function copyManualCommand(): Promise<void> {
  const current = failure.value;
  const ctx = context.value;
  if (!current) return;
  if (!ctx) {
    notify("尚未获得调用上下文，无法复制");
    return;
  }
  if (copying.value) return;
  copying.value = true;
  try {
    await sol.clipboard.writeText(current.manualCommand, {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
    if (disposed) return;
    copyStatus.value = "copied";
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copyStatus.value = "idle";
      copyTimer = undefined;
    }, 2_000);
  } catch (cause) {
    if (disposed) return;
    copyStatus.value = "failed";
    notify(`复制失败：${errorMessage(cause)}`);
  } finally {
    if (!disposed) copying.value = false;
  }
}

function shellLabel(shell: "powershell" | "posix"): string {
  return shell === "powershell" ? "PowerShell" : "POSIX 终端";
}

function startedAtTitle(entry: ProcessEntry): string {
  return `启动：${formatStartedAt(entry.startedAt)}\n标识：${entry.startedAt}`;
}

function portsTitle(entry: ProcessEntry): string {
  if (!entry.portsAvailable) return "端口信息不可用";
  if (!entry.ports.length) return "无端口";
  return entry.ports.map((item) => `${item.port}/${item.protocol} ${item.address}`).join("\n");
}

const unsubscribeEnter = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  const next = extractFilterQuery(ctx.input?.kind === "text" ? ctx.input.text : ctx.query);
  queryText.value = next;
  void nextTick(focusHeaderInput);
  if (sessionReady) void refresh();
});

const unsubscribeShow = sol.lifecycle.onShow(() => {
  const wasVisible = visible.value;
  visible.value = true;
  if (!wasVisible) {
    const interval = autoRefreshSeconds.value * 1_000;
    const last = lastRefreshedAt.value?.getTime() ?? 0;
    if (interval > 0 && Date.now() - last >= interval) void refresh();
  }
});

const unsubscribeHide = sol.lifecycle.onHide(() => {
  visible.value = false;
});

const unsubscribeSettings = sol.settings.onChange<KillSettings>((snapshot) => {
  applyAutoRefresh(snapshot.values.autoRefreshSeconds);
});

const unsubscribeSubInput = sol.ui.onSubInput((event) => {
  if (event.event === "change" && event.value !== queryText.value) {
    queryText.value = event.value;
    applySubInput(event.value);
  }
});

const unsubscribeHeaderKey = sol.ui.onHeaderKey((event) => {
  if (event.isComposing) return;
  if (event.key === "ArrowUp") {
    moveSelection(-1);
    return;
  }
  if (event.key === "ArrowDown") {
    moveSelection(1);
    return;
  }
  if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    const collapsed = event.selectionStart === event.selectionEnd;
    const atStart = collapsed && event.selectionStart === 0;
    const atEnd = collapsed && event.selectionEnd === event.value.length;
    if (!(event.key === "ArrowLeft" ? atStart : atEnd)) return;
    cycleFilterTab(event.key === "ArrowRight" ? 1 : -1);
    return;
  }
  if (event.key === "Enter") {
    const entry = selectedEntry.value;
    if (entry) void promptTerminate(entry, event.shiftKey ? "force" : "graceful");
  }
});

watch(
  displayedRows,
  (list) => {
    if (!list.length) {
      selectedKey.value = null;
      return;
    }
    if (!list.some((entry) => processKey(entry) === selectedKey.value)) {
      selectedKey.value = processKey(list[0]!);
    }
  },
  { immediate: true },
);

void sol.commands.ready().then(
  () => {
    sessionReady = true;
    if (!disposed) void refresh();
  },
  (cause: unknown) => {
    if (disposed) return;
    notify(`初始化失败：${errorMessage(cause)}`);
    loading.value = false;
  },
);

onMounted(() => {
  applyAutoRefresh(autoRefreshSeconds.value);
  void loadSettings();
  focusHeaderInput();
});

onBeforeUnmount(() => {
  disposed = true;
  unsubscribeEnter();
  unsubscribeShow();
  unsubscribeHide();
  unsubscribeSettings();
  unsubscribeSubInput();
  unsubscribeHeaderKey();
  void sol.ui.setSubInput(null).catch(() => {});
  for (const lease of iconLeases.values()) lease.release();
  iconLeases.clear();
  pendingIcons.clear();
  failedIcons.clear();
  if (refreshTimer) clearInterval(refreshTimer);
  if (copyTimer) clearTimeout(copyTimer);
  if (pidCopyTimer) clearTimeout(pidCopyTimer);
});
</script>

<template>
  <div
    ref="root"
    class="flex h-full min-h-0 flex-col bg-background text-foreground"
    @click="focusHeaderInput"
  >
    <div class="flex min-h-0 flex-1 flex-col">
      <Table class="table-fixed" container-class="shrink-0 overflow-visible">
        <colgroup>
          <col />
          <col class="w-24" />
          <col class="w-24" />
          <col class="w-40" />
          <col class="w-44" />
          <col class="w-20" />
        </colgroup>
        <TableHeader class="bg-sidebar/75 border-b border-border-subtle">
          <TableRow class="hover:bg-transparent">
            <TableHead class="pl-4">
              <Button variant="ghost" size="xs" class="-ml-2 gap-1" @click="toggleSort('name')">
                名称
                <PhCaretUp v-if="sortKey === 'name' && sortDir === 1" class="size-3" />
                <PhCaretDown v-else-if="sortKey === 'name' && sortDir === -1" class="size-3" />
                <PhArrowsDownUp v-else class="size-3 opacity-50" />
              </Button>
            </TableHead>
            <TableHead>
              <Button variant="ghost" size="xs" class="-ml-2 gap-1" @click="toggleSort('pid')">
                PID
                <PhCaretUp v-if="sortKey === 'pid' && sortDir === 1" class="size-3" />
                <PhCaretDown v-else-if="sortKey === 'pid' && sortDir === -1" class="size-3" />
                <PhArrowsDownUp v-else class="size-3 opacity-50" />
              </Button>
            </TableHead>
            <TableHead>
              <Button variant="ghost" size="xs" class="-ml-2 gap-1" @click="toggleSort('memory')">
                内存
                <PhCaretUp v-if="sortKey === 'memory' && sortDir === 1" class="size-3" />
                <PhCaretDown v-else-if="sortKey === 'memory' && sortDir === -1" class="size-3" />
                <PhArrowsDownUp v-else class="size-3 opacity-50" />
              </Button>
            </TableHead>
            <TableHead>
              <Button variant="ghost" size="xs" class="-ml-2 gap-1" @click="toggleSort('ports')">
                端口
                <PhCaretUp v-if="sortKey === 'ports' && sortDir === 1" class="size-3" />
                <PhCaretDown v-else-if="sortKey === 'ports' && sortDir === -1" class="size-3" />
                <PhArrowsDownUp v-else class="size-3 opacity-50" />
              </Button>
            </TableHead>
            <TableHead>
              <Button
                variant="ghost"
                size="xs"
                class="-ml-2 gap-1"
                @click="toggleSort('startedAt')"
              >
                启动时间
                <PhCaretUp v-if="sortKey === 'startedAt' && sortDir === 1" class="size-3" />
                <PhCaretDown v-else-if="sortKey === 'startedAt' && sortDir === -1" class="size-3" />
                <PhArrowsDownUp v-else class="size-3 opacity-50" />
              </Button>
            </TableHead>
            <TableHead class="pr-4 text-right">操作</TableHead>
          </TableRow>
        </TableHeader>
      </Table>
      <ScrollArea class="min-h-0 flex-1">
        <div
          v-if="loading && !entries.length"
          class="flex h-full items-center justify-center p-6 text-sm text-muted-foreground"
          role="status"
        >
          正在读取进程…
        </div>
        <div
          v-else-if="!displayedRows.length"
          class="flex min-h-full flex-col items-center justify-center gap-3 p-6 text-center"
          role="status"
        >
          <span
            class="flex size-12 items-center justify-center rounded-xl border border-border bg-muted/40"
          >
            <PhPower class="size-6 text-muted-foreground" aria-hidden="true" />
          </span>
          <p class="text-sm text-muted-foreground">
            {{ queryText.trim() ? "没有匹配的进程" : "暂无进程" }}
          </p>
        </div>
        <Table v-else class="table-fixed" container-class="overflow-visible py-2">
          <colgroup>
            <col />
            <col class="w-24" />
            <col class="w-24" />
            <col class="w-40" />
            <col class="w-44" />
            <col class="w-20" />
          </colgroup>
          <TableBody>
            <TableRow
              v-for="row in displayedRows"
              :key="processKey(row)"
              :data-process-key="processKey(row)"
              :data-state="isSelected(row) ? 'selected' : undefined"
              class="group/process relative isolate cursor-pointer scroll-my-2 border-0 transition-none hover:bg-transparent data-[state=selected]:bg-transparent"
              :title="
                row.terminationAllowed
                  ? '点击结束进程（Shift+点击 强制结束）'
                  : PROTECTED_PROCESS_MESSAGE
              "
              @click="promptTerminate(row, $event.shiftKey ? 'force' : 'graceful')"
            >
              <TableCell
                class="max-w-0 pl-4 before:pointer-events-none before:absolute before:inset-x-2 before:inset-y-px before:-z-10 before:rounded-lg before:border"
                :class="
                  isSelected(row)
                    ? 'before:border-[var(--result-selected-border)] before:bg-[var(--result-selected-background)]'
                    : 'before:border-transparent group-hover/process:before:bg-hover-background'
                "
              >
                <span class="flex min-w-0 items-center gap-2">
                  <img
                    v-if="iconUrls[processKey(row)]"
                    :src="iconUrls[processKey(row)]"
                    alt=""
                    class="size-5 shrink-0 rounded"
                  />
                  <span
                    v-else
                    class="flex size-5 shrink-0 items-center justify-center rounded bg-muted text-muted-foreground"
                  >
                    <PhAppWindow class="size-3" aria-hidden="true" />
                  </span>
                  <span class="truncate font-medium" :title="row.executableName ?? row.name">{{
                    row.name
                  }}</span>
                  <span
                    v-if="!row.terminationAllowed"
                    class="shrink-0 rounded-full border border-border px-1.5 py-0.5 text-xs leading-none text-muted-foreground"
                    >受保护</span
                  >
                </span>
              </TableCell>
              <TableCell class="font-mono text-xs tabular-nums text-muted-foreground">
                <button
                  type="button"
                  class="group/pid -mx-1.5 inline-flex max-w-full cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 text-left transition-colors hover:bg-muted/80 hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
                  :aria-label="`复制 PID ${row.pid}`"
                  :title="copiedPidKey === processKey(row) ? '已复制 PID' : '点击复制 PID'"
                  @click.stop="copyPid(row)"
                >
                  <span class="truncate">{{ row.pid }}</span>
                  <PhCheck
                    v-if="copiedPidKey === processKey(row)"
                    class="size-3 shrink-0 text-emerald-600 dark:text-emerald-400"
                    aria-hidden="true"
                  />
                  <PhCopy
                    v-else
                    class="size-3 shrink-0 opacity-0 transition-opacity group-hover/pid:opacity-70 group-focus-visible/pid:opacity-70"
                    aria-hidden="true"
                  />
                </button>
              </TableCell>
              <TableCell class="font-mono text-xs tabular-nums text-muted-foreground">{{
                formatMemory(row.memoryBytes)
              }}</TableCell>
              <TableCell
                class="text-xs"
                :class="row.portsAvailable ? 'text-muted-foreground' : 'text-destructive'"
                :title="portsTitle(row)"
              >
                <span class="block truncate">{{ portSummary(row.ports, row.portsAvailable) }}</span>
              </TableCell>
              <TableCell class="text-xs text-muted-foreground" :title="startedAtTitle(row)">
                {{ formatStartedAt(row.startedAt) }}
              </TableCell>
              <TableCell class="pr-4 text-right">
                <span v-if="busyKey === processKey(row)" class="text-xs text-muted-foreground"
                  >结束中…</span
                >
                <span v-else class="inline-flex items-center justify-end gap-0.5">
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    :class="!row.terminationAllowed ? 'opacity-40' : ''"
                    :aria-label="`结束 ${row.name}`"
                    :title="
                      row.terminationAllowed
                        ? '结束进程（Shift+点击 强制结束）'
                        : PROTECTED_PROCESS_MESSAGE
                    "
                    @click.stop="promptTerminate(row, $event.shiftKey ? 'force' : 'graceful')"
                  >
                    <PhPower class="size-3.5" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    :class="!row.terminationAllowed ? 'opacity-40' : 'hover:text-destructive'"
                    :aria-label="`强制结束 ${row.name}`"
                    :title="
                      row.terminationAllowed
                        ? '强制结束进程（立即终止）'
                        : PROTECTED_PROCESS_MESSAGE
                    "
                    @click.stop="promptTerminate(row, 'force')"
                  >
                    <PhLightning class="size-3.5" />
                  </Button>
                </span>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </ScrollArea>
    </div>

    <footer
      class="flex shrink-0 flex-wrap items-center gap-2 border-t border-border-subtle bg-sidebar/75 px-3 py-1.5 text-xs text-muted-foreground"
    >
      <div
        class="flex items-center gap-0.5 rounded-lg border border-border-subtle bg-background/70 p-0.5"
        role="tablist"
        aria-label="进程筛选"
      >
        <button
          v-for="tab in filterTabs"
          :key="tab.id"
          type="button"
          role="tab"
          :aria-selected="filterMode === tab.id"
          class="inline-flex h-6 items-center rounded-md px-2 text-xs font-medium transition-[background-color,color,box-shadow] duration-[110ms]"
          :class="
            filterMode === tab.id
              ? 'bg-card text-foreground shadow-[var(--shadow-xs)]'
              : 'text-muted-foreground hover:text-foreground'
          "
          @click="filterMode = tab.id"
        >
          {{ tab.label }}
        </button>
      </div>
      <Button v-if="queryText" variant="ghost" size="xs" @click="clearFilter">
        <PhX class="size-3" />清除
      </Button>
      <span v-if="portDataUnavailable" class="text-destructive">端口不可用</span>
      <div class="ml-auto flex items-center gap-2">
        <span>{{ countLabel }}</span>
        <span>上次刷新 {{ lastRefreshedLabel }}</span>
        <span v-if="refreshing" class="flex items-center gap-1">
          <PhCircleNotch class="size-3 animate-spin" aria-label="正在刷新" role="img" />
        </span>
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="刷新"
          title="刷新"
          :disabled="refreshing"
          @click="refresh"
        >
          <PhArrowClockwise class="size-3.5" />
        </Button>
      </div>
    </footer>

    <Dialog :open="failure !== null" @update:open="closeFailurePrompt">
      <DialogContent v-if="failure" class="sm:max-w-lg">
        <DialogHeader>
          <div class="flex items-start gap-2.5">
            <span
              class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-destructive/10 text-destructive"
            >
              <PhWarning class="size-4" aria-hidden="true" />
            </span>
            <div class="min-w-0 flex-1 pr-6">
              <DialogTitle class="text-destructive">
                {{ failureTitle }}：{{ failure.entry.name }}（PID {{ failure.entry.pid }}）
              </DialogTitle>
              <DialogDescription class="mt-1.5 break-all">
                {{ failure.reason }}
              </DialogDescription>
            </div>
          </div>
        </DialogHeader>
        <div class="rounded-lg border border-border bg-muted/30 p-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-xs text-muted-foreground">
              {{ shellLabel(failure.shell) }} 手动结束命令
            </span>
            <Button variant="outline" size="xs" :disabled="copying" @click="copyManualCommand">
              <PhCopy class="size-3" />{{ copyLabel }}
            </Button>
          </div>
          <code
            class="mt-1 block max-h-24 select-text overflow-auto font-mono text-xs leading-relaxed break-all whitespace-pre-wrap"
          >
            {{ failure.manualCommand }}
          </code>
        </div>
        <DialogFooter>
          <DialogClose as-child>
            <Button variant="outline" size="sm">关闭</Button>
          </DialogClose>
          <Button
            v-if="failure.mode === 'graceful'"
            variant="destructive"
            size="sm"
            :disabled="busyKey !== null"
            @click="forceTerminate"
          >
            <PhLightning class="size-3.5" />强制结束
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </div>
</template>
