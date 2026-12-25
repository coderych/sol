<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  sol,
  SolError,
  type AssetUrl,
  type CallOptions,
  type RecordingHistoryItem,
} from "@sol/sdk";
import {
  PhCaretLeft as CaretLeft,
  PhCaretRight as CaretRight,
  PhCopy as Copy,
  PhDownloadSimple as DownloadSimple,
  PhFilmStrip as FilmStrip,
  PhPlay as Play,
  PhTrash as Trash,
  PhX as X,
} from "@phosphor-icons/vue";
import { Button, EmptyState, ScrollArea } from "@sol/ui";

const props = defineProps<{
  callOpts: () => CallOptions;
  refreshKey?: number;
}>();

const items = ref<RecordingHistoryItem[]>([]);
const filterFormat = ref<"all" | "mp4" | "gif">("all");
const activeTaskId = ref<string | null>(null);
const previewUrl = ref("");
const loading = ref(true);
const busy = ref(false);
const error = ref("");
let activeAssetUrl: AssetUrl | null = null;
let lightboxRevision = 0;
const thumbUrls = ref<Record<string, string>>({});
const thumbLeases = new Map<string, { assetId: string; release: () => void }>();
const pendingThumbs = new Set<string>();
const gridEl = ref<HTMLElement | null>(null);
let thumbObserver: IntersectionObserver | null = null;
let disposed = false;

const filteredItems = computed(() => {
  if (filterFormat.value === "all") return items.value;
  return items.value.filter((item) => item.format === filterFormat.value);
});

const activeIndex = computed(() =>
  filteredItems.value.findIndex((item) => item.taskId === activeTaskId.value),
);

const activeItem = computed(() =>
  activeIndex.value >= 0 ? filteredItems.value[activeIndex.value] : null,
);

const totalBytes = computed(() => filteredItems.value.reduce((sum, i) => sum + i.byteSize, 0));

function releaseActiveUrl() {
  if (activeAssetUrl) {
    activeAssetUrl.release();
    activeAssetUrl = null;
  }
  previewUrl.value = "";
}

function releaseThumbs() {
  for (const lease of thumbLeases.values()) {
    lease.release();
  }
  thumbLeases.clear();
  thumbUrls.value = {};
}

async function ensureThumb(item: RecordingHistoryItem) {
  if (disposed || pendingThumbs.has(item.taskId)) return;
  const existing = thumbLeases.get(item.taskId);
  if (existing?.assetId === item.assetId) return;
  if (existing) {
    existing.release();
    thumbLeases.delete(item.taskId);
  }
  pendingThumbs.add(item.taskId);
  try {
    const asset = await sol.assets.getUrl(item.assetId, props.callOpts());
    if (disposed || !items.value.some((entry) => entry.taskId === item.taskId)) {
      asset.release();
      return;
    }
    thumbLeases.set(item.taskId, { assetId: item.assetId, release: asset.release });
    thumbUrls.value = { ...thumbUrls.value, [item.taskId]: asset.url };
  } catch {
    // Ignore transient thumbnail load errors
  } finally {
    pendingThumbs.delete(item.taskId);
  }
}

function observeThumbCards() {
  thumbObserver?.disconnect();
  const content = gridEl.value;
  const root = content?.closest<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? content;
  if (!content || !root || typeof IntersectionObserver === "undefined") {
    for (const item of filteredItems.value) void ensureThumb(item);
    return;
  }
  thumbObserver = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const taskId = (entry.target as HTMLElement).dataset.taskId;
        if (!taskId) continue;
        const item = items.value.find((candidate) => candidate.taskId === taskId);
        if (item) void ensureThumb(item);
        thumbObserver?.unobserve(entry.target);
      }
    },
    { root, rootMargin: "200px" },
  );
  for (const card of content.querySelectorAll<HTMLElement>("[data-task-id]")) {
    thumbObserver.observe(card);
  }
}

function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const m = String(Math.floor(totalSec / 60)).padStart(2, "0");
  const s = String(totalSec % 60).padStart(2, "0");
  return `${m}:${s}`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatTime(ts?: number): string {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  ) {
    return `今天 ${hm}`;
  }
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`;
}

function formatExportFileName(ext: "mp4" | "gif", createdAtSec?: number): string {
  const d = createdAtSec ? new Date(createdAtSec * 1000) : new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`;
  return `${stamp}.${ext}`;
}

async function openLightbox(item: RecordingHistoryItem | null) {
  const rev = ++lightboxRevision;
  activeTaskId.value = item?.taskId ?? null;
  releaseActiveUrl();
  if (!item) return;
  try {
    const asset = await sol.assets.getUrl(item.assetId, props.callOpts());
    if (disposed || rev !== lightboxRevision) {
      asset.release();
      return;
    }
    activeAssetUrl = asset;
    previewUrl.value = asset.url;
  } catch (cause) {
    if (rev === lightboxRevision) {
      error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
    }
  }
}

function stepLightbox(delta: number) {
  if (activeIndex.value < 0 || filteredItems.value.length === 0) return;
  const nextIdx =
    (activeIndex.value + delta + filteredItems.value.length) % filteredItems.value.length;
  void openLightbox(filteredItems.value[nextIdx]);
}

async function refresh() {
  loading.value = true;
  error.value = "";
  try {
    const res = await sol.screen.record.history(props.callOpts());
    items.value = res.items;
    const activeIds = new Set(res.items.map((item) => item.taskId));
    for (const [taskId, lease] of thumbLeases) {
      if (!activeIds.has(taskId)) {
        lease.release();
        thumbLeases.delete(taskId);
        const nextUrls = { ...thumbUrls.value };
        delete nextUrls[taskId];
        thumbUrls.value = nextUrls;
      }
    }
    if (activeTaskId.value && !res.items.some((item) => item.taskId === activeTaskId.value)) {
      await openLightbox(null);
    }
    await nextTick();
    observeThumbCards();
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    loading.value = false;
  }
}

async function copyItem(item: RecordingHistoryItem) {
  if (busy.value) return;
  busy.value = true;
  try {
    await sol.clipboard.writeAsset(
      item.assetId,
      formatExportFileName(item.format, item.createdAt),
      props.callOpts(),
    );
    await sol.ui.toast({ message: "已复制到剪贴板", tone: "success" });
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function exportItem(item: RecordingHistoryItem) {
  if (busy.value) return;
  busy.value = true;
  try {
    const ext = item.format;
    const res = await sol.assets.export(
      item.assetId,
      {
        suggestedName: formatExportFileName(ext, item.createdAt),
        format: ext,
      },
      props.callOpts(),
    );
    if (res.saved) {
      await sol.ui.toast({ message: "录屏已导出保存", tone: "success" });
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function removeItem(taskId: string) {
  if (busy.value) return;
  busy.value = true;
  try {
    const prevIdx = filteredItems.value.findIndex((item) => item.taskId === taskId);
    await sol.screen.record.deleteHistory(taskId, props.callOpts());
    const lease = thumbLeases.get(taskId);
    if (lease) {
      lease.release();
      thumbLeases.delete(taskId);
    }
    if (taskId in thumbUrls.value) {
      const nextUrls = { ...thumbUrls.value };
      delete nextUrls[taskId];
      thumbUrls.value = nextUrls;
    }
    items.value = items.value.filter((item) => item.taskId !== taskId);
    if (activeTaskId.value === taskId) {
      const next = filteredItems.value[prevIdx] ?? filteredItems.value[prevIdx - 1] ?? null;
      await openLightbox(next);
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (!activeTaskId.value || e.isComposing || e.keyCode === 229) return;
  if (e.key === "ArrowLeft") {
    e.preventDefault();
    stepLightbox(-1);
  } else if (e.key === "ArrowRight") {
    e.preventDefault();
    stepLightbox(1);
  }
}

const unsubscribeDefaultAction = sol.ui.onDefaultAction((event) => {
  if (event.action === "escape" && activeTaskId.value) {
    event.preventDefault();
    void openLightbox(null);
  }
});

onMounted(() => {
  window.addEventListener("keydown", onKeyDown, true);
  void refresh();
});

watch(
  () => props.refreshKey,
  () => {
    void refresh();
  },
);

watch(filteredItems, () => {
  void nextTick(observeThumbCards);
});

onBeforeUnmount(() => {
  disposed = true;
  lightboxRevision++;
  thumbObserver?.disconnect();
  thumbObserver = null;
  unsubscribeDefaultAction();
  window.removeEventListener("keydown", onKeyDown, true);
  releaseActiveUrl();
  releaseThumbs();
});
</script>

<template>
  <div class="relative flex h-full w-full flex-col bg-background text-foreground">
    <!-- 轻量筛选与状态条（避免与宿主标题栏形成双 Header） -->
    <div class="flex items-center justify-between px-3.5 pt-2.5 pb-1">
      <div
        class="flex items-center gap-0.5 rounded-lg border border-border-subtle bg-sidebar p-0.5 text-xs"
      >
        <button
          v-for="tab in [
            { id: 'all', label: '全部' },
            { id: 'mp4', label: 'MP4' },
            { id: 'gif', label: 'GIF' },
          ] as const"
          :key="tab.id"
          type="button"
          class="rounded-md px-2.5 py-0.5 text-xs font-medium transition-[background-color,color,box-shadow] duration-[110ms]"
          :class="
            filterFormat === tab.id
              ? 'bg-card text-foreground shadow-[var(--shadow-xs)]'
              : 'text-muted-foreground hover:text-foreground'
          "
          @click="filterFormat = tab.id"
        >
          {{ tab.label }}
        </button>
      </div>

      <div
        v-if="filteredItems.length > 0"
        class="flex items-center gap-2 text-xs text-muted-foreground tabular-nums"
      >
        <span>共 {{ filteredItems.length }} 项</span>
        <span>{{ formatBytes(totalBytes) }}</span>
      </div>
    </div>

    <div
      v-if="error"
      class="mx-4 mt-2.5 rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-1.5 text-xs text-destructive"
    >
      {{ error }}
    </div>

    <div
      v-if="loading"
      class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
    >
      正在加载录屏历史...
    </div>

    <EmptyState
      v-else-if="filteredItems.length === 0"
      class="flex-1"
      title="暂无录屏历史"
      description="完成屏幕录制后会自动保存记录到这里"
    >
      <template #icon>
        <FilmStrip class="size-5" />
      </template>
    </EmptyState>

    <!-- 媒体卡片网格 -->
    <ScrollArea v-else class="min-h-0 flex-1">
      <div ref="gridEl" class="p-3.5">
        <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
          <div
            v-for="item in filteredItems"
            :key="item.taskId"
            :data-task-id="item.taskId"
            class="group relative flex flex-col overflow-hidden rounded-xl border border-border bg-card shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-[140ms] hover:border-foreground/25 hover:shadow-[var(--shadow-popover)]"
          >
            <button
              type="button"
              class="relative flex aspect-[16/10] w-full items-center justify-center overflow-hidden bg-zinc-950/90"
              @click="void openLightbox(item)"
            >
              <img
                v-if="thumbUrls[item.taskId] && item.format === 'gif'"
                :src="thumbUrls[item.taskId]"
                alt="录屏预览"
                class="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]"
              />
              <video
                v-else-if="thumbUrls[item.taskId]"
                :src="`${thumbUrls[item.taskId]}#t=0.1`"
                muted
                preload="metadata"
                playsinline
                class="pointer-events-none h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]"
              />
              <div
                class="absolute inset-0 flex items-center justify-center transition-colors"
                :class="thumbUrls[item.taskId] ? 'bg-black/15 group-hover:bg-black/30' : ''"
              >
                <div
                  class="flex size-10 items-center justify-center rounded-full shadow-md transition-transform duration-200 group-hover:scale-110"
                  :class="
                    thumbUrls[item.taskId]
                      ? 'bg-black/55 text-white backdrop-blur-xs'
                      : 'bg-primary/90 text-primary-foreground'
                  "
                >
                  <Play class="size-4.5 translate-x-[1px]" />
                </div>
              </div>

              <span
                class="absolute top-2 left-2 rounded-md bg-white/15 px-1.5 py-0.5 font-mono text-xs font-semibold text-white uppercase backdrop-blur-xs"
              >
                {{ item.format }}
              </span>

              <span
                class="absolute right-2 bottom-2 rounded-md bg-black/70 px-1.5 py-0.5 font-mono text-xs text-white tabular-nums backdrop-blur-xs"
              >
                {{ formatDuration(item.elapsedMs) }}
              </span>

              <span
                v-if="item.width && item.height"
                class="absolute bottom-2 left-2 rounded-md bg-black/70 px-1.5 py-0.5 font-mono text-xs text-white/90 tabular-nums backdrop-blur-xs"
              >
                {{ item.width }}×{{ item.height }}
              </span>
            </button>

            <div class="flex items-center justify-between gap-1.5 px-2.5 py-1.5">
              <div class="min-w-0">
                <div class="truncate text-xs font-medium text-foreground/90 tabular-nums">
                  {{ formatTime(item.createdAt) || "刚刚录制" }}
                </div>
                <div class="text-xs text-muted-foreground tabular-nums">
                  {{ formatBytes(item.byteSize) }}
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  title="复制"
                  :disabled="busy"
                  class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground disabled:opacity-40"
                  @click.stop="void copyItem(item)"
                >
                  <Copy class="size-3.5" />
                </button>
                <button
                  type="button"
                  title="导出"
                  :disabled="busy"
                  class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground disabled:opacity-40"
                  @click.stop="void exportItem(item)"
                >
                  <DownloadSimple class="size-3.5" />
                </button>
                <button
                  type="button"
                  title="删除"
                  :disabled="busy"
                  class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground transition hover:bg-destructive/15 hover:text-destructive disabled:opacity-40"
                  @click.stop="void removeItem(item.taskId)"
                >
                  <Trash class="size-3.5" />
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </ScrollArea>

    <!-- 播放器灯箱预览 -->
    <div
      v-if="activeItem"
      class="absolute inset-0 z-30 flex flex-col bg-background/96 backdrop-blur-md"
    >
      <div class="flex items-center justify-between border-b border-border/70 px-4 py-2.5">
        <div class="flex items-center gap-2 text-xs text-muted-foreground">
          <span class="rounded-md bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
            {{ activeItem.format.toUpperCase() }}
          </span>
          <span class="font-mono text-foreground tabular-nums">
            {{ formatDuration(activeItem.elapsedMs) }}
          </span>
          <span v-if="activeItem.width && activeItem.height" class="font-mono tabular-nums">
            {{ activeItem.width }} × {{ activeItem.height }}
          </span>
          <span class="tabular-nums">{{ formatBytes(activeItem.byteSize) }}</span>
          <span v-if="activeItem.createdAt" class="tabular-nums">
            {{ formatTime(activeItem.createdAt) }}
          </span>
        </div>
        <button
          type="button"
          title="返回列表 (Esc)"
          class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
          @click="void openLightbox(null)"
        >
          <X class="size-4" />
        </button>
      </div>

      <div class="relative flex min-h-0 flex-1 items-center justify-center p-4">
        <button
          v-if="filteredItems.length > 1"
          type="button"
          title="上一个"
          class="absolute left-3 z-10 inline-flex size-8 items-center justify-center rounded-full border border-border bg-background/85 text-foreground shadow-sm backdrop-blur-xs hover:bg-accent"
          @click="stepLightbox(-1)"
        >
          <CaretLeft class="size-4" />
        </button>

        <div
          class="flex h-full w-full items-center justify-center overflow-hidden rounded-xl border border-border/60 bg-black"
        >
          <video
            v-if="activeItem.format === 'mp4' && previewUrl"
            :src="previewUrl"
            controls
            autoplay
            playsinline
            class="h-full max-h-full w-full object-contain"
          />
          <img
            v-else-if="previewUrl"
            :src="previewUrl"
            alt="GIF 预览"
            class="h-full max-h-full w-full object-contain"
          />
          <span v-else class="text-xs text-muted-foreground">加载中...</span>
        </div>

        <button
          v-if="filteredItems.length > 1"
          type="button"
          title="下一个"
          class="absolute right-3 z-10 inline-flex size-8 items-center justify-center rounded-full border border-border bg-background/85 text-foreground shadow-sm backdrop-blur-xs hover:bg-accent"
          @click="stepLightbox(1)"
        >
          <CaretRight class="size-4" />
        </button>
      </div>

      <div class="flex items-center justify-between border-t border-border/70 px-4 py-2.5">
        <span class="text-xs text-muted-foreground tabular-nums">
          {{ activeIndex + 1 }} / {{ filteredItems.length }}
        </span>
        <div class="flex items-center gap-2">
          <Button
            size="sm"
            variant="ghost"
            class="h-8 text-muted-foreground hover:text-destructive"
            :disabled="busy"
            @click="void removeItem(activeItem.taskId)"
          >
            <Trash class="mr-1 size-3.5" />
            删除
          </Button>
          <Button
            size="sm"
            variant="outline"
            class="h-8"
            :disabled="busy"
            @click="void copyItem(activeItem)"
          >
            <Copy class="mr-1.5 size-3.5" />
            复制到剪贴板
          </Button>
          <Button size="sm" class="h-8" :disabled="busy" @click="void exportItem(activeItem)">
            <DownloadSimple class="mr-1.5 size-3.5" />
            导出
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
