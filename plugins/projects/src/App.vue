<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  sol,
  type EditorInstallHelp,
  type InvocationContext,
  type JsonValue,
  type RecentWorkspace,
  type WorkspaceWarning,
} from "@sol/sdk";
import { Button, EmptyState, Kbd, ScrollArea } from "@sol/ui";
import { PhArrowClockwise, PhCopy, PhFolder, PhWarningCircle, PhX } from "@phosphor-icons/vue";
import {
  editorHelpText,
  filterWorkspaces,
  parseEditorHelp,
  readWorkspacePreferences,
  shortPath,
  sourceAvailable,
  stripWorkspaceTrigger,
  type WorkspacePreferences,
  type WorkspaceScope,
} from "./lib/projects.js";

/**
 * 内容区高度的合理边界：
 * - 下限必须低于单行结果项，否则只剩 1 项时会多出留白；
 * - 上限对齐 6 条结果（上下内边距 16px + 6 行 × 48px + 5 个 2px 间距 = 314px），
 *   超出后在列表内滚动，避免窗口过高。
 */
const MIN_CONTENT_HEIGHT = 32;
const MAX_CONTENT_HEIGHT = 314;
/** 视口与内容高度的允许误差，覆盖宿主边框/滚动条带来的 1~2px 偏差。 */
const VIEWPORT_TOLERANCE = 8;

const context = ref<InvocationContext | null>(null);
const items = ref<RecentWorkspace[]>([]);
const warnings = ref<WorkspaceWarning[]>([]);
const search = ref("");
const scope = ref<WorkspaceScope>("vscode");
const preferences = ref<WorkspacePreferences>(readWorkspacePreferences({}));
const loading = ref(false);
const loadError = ref("");
const launchHelp = ref<EditorInstallHelp | null>(null);
const launchError = ref("");
const lastFailedItem = ref<RecentWorkspace | null>(null);
const copyNotice = ref("");
const openingPath = ref<string | null>(null);
const selectedIndex = ref(0);
const contentEl = ref<HTMLElement | null>(null);
const unsubscribers: Array<() => void> = [];
let subInputEnabled = false;
let contentObserver: ResizeObserver | null = null;
let lastReportedHeight = 0;

const filtered = computed(() =>
  filterWorkspaces(items.value, preferences.value, search.value, scope.value),
);

const visibleWarnings = computed(() => {
  if (filtered.value.length) return [];
  return warnings.value.filter(
    (warning: WorkspaceWarning) =>
      sourceAvailable(warning.source, preferences.value) &&
      (scope.value === "idea" ? warning.source === "idea" : warning.source !== "idea"),
  );
});

const placeholder = computed(() =>
  scope.value === "idea" ? "搜索 IDEA 最近项目…" : "搜索 VS Code 最近项目…",
);

const modKey = computed(() =>
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl",
);

watch(filtered, () => {
  selectedIndex.value = 0;
  void nextTick(() => void reportContentHeight());
});

function callOptions() {
  return context.value
    ? { invocationId: context.value.invocationId, signal: context.value.signal }
    : {};
}

async function notify(message: string, tone: "info" | "success" | "error" = "info") {
  await sol.ui.toast({ message, tone }).catch(() => {});
}

function readPreferences(values: Record<string, JsonValue>): void {
  preferences.value = readWorkspacePreferences(values);
}

/** 直接测量列表/空状态容器的自然高度，避免按行数假设行高造成底部留白。 */
function measuredContentHeight(): number {
  const measured = contentEl.value?.getBoundingClientRect().height ?? 0;
  if (!Number.isFinite(measured) || measured <= 0) return MIN_CONTENT_HEIGHT;
  return Math.min(MAX_CONTENT_HEIGHT, Math.max(MIN_CONTENT_HEIGHT, Math.ceil(measured)));
}

/**
 * 上报内容区实测高度，由宿主按会话的 Header/边框换算窗口总高度。
 * 内容高度未变且插件视口已贴合时跳过；宿主把窗口改回默认高度时视口偏离，
 * 会重新声明以自愈，因此搜索结果数量变化总能带动窗口高度变化。
 */
async function reportContentHeight(force = false): Promise<void> {
  const height = measuredContentHeight();
  if (
    !force &&
    Math.abs(height - lastReportedHeight) < 2 &&
    Math.abs(window.innerHeight - height) <= VIEWPORT_TOLERANCE
  )
    return;
  lastReportedHeight = height;
  await sol.ui.setWindowSize({ contentHeight: height }).catch(() => {});
}

async function syncSubInput(focus: boolean): Promise<void> {
  try {
    await sol.ui.setSubInput({
      value: search.value,
      placeholder: placeholder.value,
      focus: false,
      focusHeader: focus,
    });
    subInputEnabled = true;
  } catch {
    subInputEnabled = false;
  }
}

async function load(): Promise<void> {
  loading.value = true;
  loadError.value = "";
  try {
    const result = await sol.workspace.recent(callOptions());
    items.value = result.items;
    warnings.value = result.warnings;
    selectedIndex.value = 0;
    void nextTick(() => void reportContentHeight(true));
  } catch (cause) {
    loadError.value = cause instanceof Error ? cause.message : String(cause);
    void notify(`读取最近项目失败：${loadError.value}`, "error");
  } finally {
    loading.value = false;
  }
}

async function openWorkspace(item: RecentWorkspace): Promise<void> {
  if (openingPath.value) return;
  openingPath.value = item.path;
  try {
    await sol.workspace.open(
      {
        source: item.source,
        path: item.path,
        newWindow: preferences.value.openInNewWindow,
      },
      callOptions(),
    );
    launchHelp.value = null;
    launchError.value = "";
    lastFailedItem.value = null;
    copyNotice.value = "";
    await sol.window.hide().catch(() => {});
  } catch (cause) {
    // 编辑器命令缺失时，toast 在插件窗口只是系统通知，一闪而过；把安装步骤
    // 渲染进内容区，用户才能按步骤装好 code / idea 命令后再重试。
    const help = parseEditorHelp(cause);
    launchHelp.value = help;
    lastFailedItem.value = help ? item : null;
    const detail = cause instanceof Error ? cause.message : String(cause);
    launchError.value = help ? "" : `打开「${item.name}」失败：${detail}`;
    copyNotice.value = "";
    void notify(
      help ? `${help.title}，请在页面中查看安装步骤` : `打开「${item.name}」失败：${detail}`,
      "error",
    );
  } finally {
    openingPath.value = null;
  }
}

function retryOpen(): void {
  const item = lastFailedItem.value;
  if (item) void openWorkspace(item);
}

async function copyText(value: string, label: string): Promise<void> {
  try {
    await sol.clipboard.writeText(value, callOptions());
    copyNotice.value = `已复制${label}`;
  } catch {
    copyNotice.value = "复制失败，请手动选中文本复制";
  }
}

function moveSelection(delta: number): void {
  const total = filtered.value.length;
  if (!total) return;
  selectedIndex.value = (selectedIndex.value + delta + total) % total;
  void nextTick(() => {
    document
      .querySelector(`[data-workspace-index="${selectedIndex.value}"]`)
      ?.scrollIntoView({ block: "nearest" });
  });
}

function openSelected(): void {
  const item = filtered.value[selectedIndex.value];
  if (item) void openWorkspace(item);
}

function shortcutLabel(index: number): string {
  return `${modKey.value}+${index === 9 ? 0 : index + 1}`;
}

function handleGlobalKeydown(event: KeyboardEvent): void {
  if (event.key === "F5" || ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "r")) {
    event.preventDefault();
    void load();
    return;
  }
  if ((event.metaKey || event.ctrlKey) && /^[0-9]$/.test(event.key)) {
    const index = event.key === "0" ? 9 : Number(event.key) - 1;
    const item = filtered.value[index];
    if (item) {
      event.preventDefault();
      void openWorkspace(item);
    }
  }
}

function handleWindowResize(): void {
  void reportContentHeight();
}

onMounted(() => {
  unsubscribers.push(
    sol.lifecycle.onEnter(async (next) => {
      context.value = next;
      scope.value = next.commandCode === "idea" ? "idea" : "vscode";
      search.value = stripWorkspaceTrigger(next.query);
      try {
        const snapshot = await sol.settings.get<Record<string, JsonValue>>({
          invocationId: next.invocationId,
          signal: next.signal,
        });
        readPreferences(snapshot.values);
      } catch (cause) {
        void notify(
          `读取设置失败：${cause instanceof Error ? cause.message : String(cause)}`,
          "error",
        );
      }
      await load();
      await syncSubInput(true);
      void reportContentHeight(true);
    }),
    sol.ui.onSubInput((event) => {
      if (event.event === "navigate") {
        if (event.direction === "up" || event.direction === "down") {
          moveSelection(event.direction === "down" ? 1 : -1);
        }
        return;
      }
      if (event.value !== search.value) {
        search.value = event.value;
        selectedIndex.value = 0;
      }
      if (event.event === "submit") openSelected();
    }),
    sol.settings.onChange((snapshot) => readPreferences(snapshot.values)),
  );
  window.addEventListener("keydown", handleGlobalKeydown);
  window.addEventListener("resize", handleWindowResize);
  contentObserver = new ResizeObserver(() => void reportContentHeight());
  if (contentEl.value) contentObserver.observe(contentEl.value);
  void sol.commands.ready();
});

onBeforeUnmount(() => {
  for (const unsubscribe of unsubscribers) unsubscribe();
  window.removeEventListener("keydown", handleGlobalKeydown);
  window.removeEventListener("resize", handleWindowResize);
  contentObserver?.disconnect();
  if (subInputEnabled) void sol.ui.setSubInput(null).catch(() => {});
});
</script>

<template>
  <div class="flex h-full min-h-0 flex-col overflow-hidden bg-background text-foreground">
    <div
      v-if="loadError"
      class="flex shrink-0 items-start gap-2 border-b border-destructive/30 bg-destructive/10 px-3 py-1.5 text-[11px] text-destructive"
      role="alert"
    >
      <PhWarningCircle class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <span class="min-w-0 flex-1">{{ loadError }}</span>
      <button type="button" class="shrink-0 underline" @click="load">重试</button>
    </div>

    <ScrollArea type="hover" :horizontal="false" class="min-h-0 flex-1" aria-label="最近项目列表">
      <div ref="contentEl" data-slot="workspace-content">
        <div
          v-if="launchHelp"
          data-slot="editor-help"
          class="border-b border-amber-500/30 bg-amber-500/10 px-4 py-3"
          role="alert"
        >
          <div class="flex items-start gap-2">
            <PhWarningCircle class="mt-0.5 size-4 shrink-0 text-amber-500" aria-hidden="true" />
            <div class="min-w-0 flex-1">
              <div class="flex items-start justify-between gap-2">
                <p class="text-[13px] font-medium leading-5">{{ launchHelp.title }}</p>
                <button
                  type="button"
                  class="flex shrink-0 items-center gap-0.5 text-[11px] text-muted-foreground transition-colors hover:text-foreground"
                  @click="launchHelp = null"
                >
                  <PhX class="size-3" aria-hidden="true" />关闭
                </button>
              </div>
              <p class="mt-1 text-[11px] leading-5 text-muted-foreground">
                {{ launchHelp.hint }}
              </p>
              <ol class="mt-2 space-y-1">
                <li
                  v-for="(step, index) in launchHelp.steps"
                  :key="index"
                  class="flex gap-2 text-[11px] leading-5"
                >
                  <span class="shrink-0 font-mono text-amber-600 dark:text-amber-400"
                    >{{ index + 1 }}.</span
                  >
                  <span class="min-w-0">{{ step }}</span>
                </li>
              </ol>
              <div class="mt-2 flex flex-wrap items-center gap-1.5">
                <code class="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px]">{{
                  launchHelp.command
                }}</code>
                <Button
                  variant="outline"
                  size="sm"
                  class="h-6 gap-1 px-2 text-[11px]"
                  @click="copyText(launchHelp.command, '命令名')"
                >
                  <PhCopy class="size-3" aria-hidden="true" />复制命令
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 gap-1 px-2 text-[11px]"
                  @click="copyText(editorHelpText(launchHelp), '安装说明')"
                >
                  <PhCopy class="size-3" aria-hidden="true" />复制说明
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  class="h-6 gap-1 px-2 text-[11px]"
                  @click="retryOpen"
                >
                  <PhArrowClockwise class="size-3" aria-hidden="true" />重试打开
                </Button>
              </div>
              <p class="mt-1.5 break-all font-mono text-[10px] leading-4 text-muted-foreground">
                {{ launchHelp.docsUrl }}
              </p>
              <p
                v-if="copyNotice"
                class="mt-1 text-[11px]"
                :class="
                  copyNotice.startsWith('已复制')
                    ? 'text-emerald-600 dark:text-emerald-400'
                    : 'text-destructive'
                "
              >
                {{ copyNotice }}
              </p>
            </div>
          </div>
        </div>

        <div
          v-if="launchError"
          class="flex shrink-0 items-start gap-2 border-b border-destructive/30 bg-destructive/10 px-3 py-1.5 text-[11px] text-destructive"
          role="alert"
        >
          <PhWarningCircle class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
          <span class="min-w-0 flex-1">{{ launchError }}</span>
          <button type="button" class="shrink-0 underline" @click="launchError = ''">关闭</button>
        </div>

        <div
          v-if="loading && !items.length"
          class="flex h-40 items-center justify-center text-xs text-muted-foreground"
        >
          正在读取编辑器最近项目…
        </div>

        <EmptyState
          v-else-if="!filtered.length"
          :title="search ? '没有匹配的最近项目' : '还没有最近项目'"
          :description="
            visibleWarnings.length
              ? visibleWarnings.map((w) => w.message).join(' ')
              : '在 VS Code 或 IntelliJ IDEA 中打开一个项目后刷新；已删除的路径不会显示。'
          "
        >
          <template #icon>
            <PhFolder class="size-5 text-muted-foreground" weight="duotone" aria-hidden="true" />
          </template>
          <Button variant="outline" size="sm" class="gap-1.5" :disabled="loading" @click="load">
            <PhArrowClockwise class="size-3.5" /> 重新扫描
          </Button>
        </EmptyState>

        <div v-else class="space-y-0.5 p-2">
          <button
            v-for="(item, index) in filtered"
            :key="`${item.source}-${item.path}`"
            type="button"
            :data-workspace-index="index"
            class="group relative flex h-12 w-full cursor-default items-center gap-3 rounded-lg border px-3 text-left transition-[background-color,border-color] duration-[100ms]"
            :class="
              index === selectedIndex
                ? 'border-[var(--result-selected-border)] bg-[var(--result-selected-background)]'
                : 'border-transparent hover:bg-hover-background'
            "
            :disabled="openingPath !== null"
            :title="item.path"
            @click="openWorkspace(item)"
            @mouseenter="selectedIndex = index"
          >
            <PhFolder class="size-5 shrink-0 text-amber-500" weight="fill" aria-hidden="true" />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-[14px] font-medium leading-5 text-foreground">
                {{ item.name }}
              </span>
              <span class="block truncate font-mono text-[11.5px] leading-4 text-muted-foreground">
                {{ openingPath === item.path ? "正在打开…" : shortPath(item.path) }}
              </span>
            </span>
            <Kbd v-if="index < 10" size="xs" class="shrink-0">
              {{ shortcutLabel(index) }}
            </Kbd>
          </button>
        </div>
      </div>
    </ScrollArea>
  </div>
</template>
