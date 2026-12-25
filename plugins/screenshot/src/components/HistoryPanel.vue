<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { sol, SolError, type CallOptions } from "@sol/sdk";
import {
  PhCaretLeft as CaretLeft,
  PhCaretRight as CaretRight,
  PhCopy as Copy,
  PhDownloadSimple as DownloadSimple,
  PhImage as ImageIcon,
  PhMagnifyingGlassPlus as ZoomIn,
  PhTrash as Trash,
  PhX as X,
} from "@phosphor-icons/vue";
import { Button, EmptyState, ScrollArea } from "@sol/ui";
import {
  clearScreenshotHistory,
  dataUrlToBytes,
  deleteScreenshotHistory,
  loadScreenshotDataUrl,
  loadScreenshotHistory,
  type ScreenshotHistoryItem,
} from "../lib/history";

const props = defineProps<{
  callOpts: () => CallOptions;
  refreshKey?: number;
}>();

const items = ref<ScreenshotHistoryItem[]>([]);
const thumbs = ref<Record<string, string>>({});
const pendingThumbs = new Set<string>();
const gridEl = ref<HTMLElement | null>(null);
let thumbObserver: IntersectionObserver | null = null;
let disposed = false;
const activeId = ref<string | null>(null);
const loading = ref(true);
const busy = ref(false);
const error = ref("");

const activeIndex = computed(() => items.value.findIndex((item) => item.id === activeId.value));
const activeItem = computed(() => (activeIndex.value >= 0 ? items.value[activeIndex.value] : null));
const activeDataUrl = computed(() => (activeId.value ? (thumbs.value[activeId.value] ?? "") : ""));

const totalBytes = computed(() => items.value.reduce((sum, item) => sum + item.byteSize, 0));

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatTime(ts: number): string {
  const d = new Date(ts);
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

async function ensureThumb(id: string) {
  if (disposed || thumbs.value[id] || pendingThumbs.has(id)) return;
  pendingThumbs.add(id);
  try {
    const dataUrl = await loadScreenshotDataUrl(id, props.callOpts()).catch(() => null);
    if (!disposed && dataUrl && items.value.some((item) => item.id === id)) {
      thumbs.value = { ...thumbs.value, [id]: dataUrl };
    }
  } finally {
    pendingThumbs.delete(id);
  }
}

function observeThumbCards() {
  thumbObserver?.disconnect();
  const content = gridEl.value;
  const root = content?.closest<HTMLElement>('[data-slot="scroll-area-viewport"]') ?? content;
  if (!content || !root || typeof IntersectionObserver === "undefined") {
    for (const item of items.value) void ensureThumb(item.id);
    return;
  }
  thumbObserver = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const id = (entry.target as HTMLElement).dataset.historyId;
        if (id) void ensureThumb(id);
        thumbObserver?.unobserve(entry.target);
      }
    },
    { root, rootMargin: "200px" },
  );
  for (const card of content.querySelectorAll<HTMLElement>("[data-history-id]")) {
    thumbObserver.observe(card);
  }
}

async function refresh() {
  loading.value = true;
  error.value = "";
  try {
    const list = await loadScreenshotHistory(props.callOpts());
    items.value = list;
    const validIds = new Set(list.map((item) => item.id));
    const pruned: Record<string, string> = {};
    for (const [id, url] of Object.entries(thumbs.value)) {
      if (validIds.has(id)) pruned[id] = url;
    }
    thumbs.value = pruned;
    if (activeId.value && !validIds.has(activeId.value)) {
      activeId.value = null;
    }
    await nextTick();
    observeThumbCards();
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    loading.value = false;
  }
}

function openLightbox(id: string) {
  activeId.value = id;
  void ensureThumb(id);
}

function stepLightbox(delta: number) {
  if (activeIndex.value < 0 || items.value.length === 0) return;
  const nextIdx = (activeIndex.value + delta + items.value.length) % items.value.length;
  openLightbox(items.value[nextIdx].id);
}

async function copyItem(item: ScreenshotHistoryItem) {
  if (busy.value) return;
  busy.value = true;
  try {
    await ensureThumb(item.id);
    const dataUrl = thumbs.value[item.id];
    if (!dataUrl) throw new Error("未找到截屏图像数据");
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: dataUrlToBytes(dataUrl) },
      props.callOpts(),
    );
    try {
      await sol.clipboard.writeImage(asset.assetId, props.callOpts());
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
    await sol.ui.toast({ message: "截屏已复制到剪贴板", tone: "success" });
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function exportItem(item: ScreenshotHistoryItem) {
  if (busy.value) return;
  busy.value = true;
  try {
    await ensureThumb(item.id);
    const dataUrl = thumbs.value[item.id];
    if (!dataUrl) throw new Error("未找到截屏图像数据");
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: dataUrlToBytes(dataUrl) },
      props.callOpts(),
    );
    const d = new Date(item.createdAt);
    const pad = (n: number) => String(n).padStart(2, "0");
    const stamp = `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`;
    let res;
    try {
      res = await sol.assets.export(
        asset.assetId,
        { suggestedName: `${stamp}.png`, format: "png" },
        props.callOpts(),
      );
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
    if (res.saved) {
      await sol.ui.toast({ message: "截屏已导出保存", tone: "success" });
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function removeItem(id: string) {
  if (busy.value) return;
  busy.value = true;
  try {
    const prevIdx = items.value.findIndex((item) => item.id === id);
    await deleteScreenshotHistory(id, props.callOpts());
    items.value = items.value.filter((item) => item.id !== id);
    if (id in thumbs.value) {
      const nextThumbs = { ...thumbs.value };
      delete nextThumbs[id];
      thumbs.value = nextThumbs;
    }
    if (activeId.value === id) {
      const next = items.value[prevIdx] ?? items.value[prevIdx - 1] ?? null;
      activeId.value = next?.id ?? null;
      if (activeId.value) void ensureThumb(activeId.value);
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function clearAll() {
  if (busy.value || items.value.length === 0) return;
  busy.value = true;
  try {
    await clearScreenshotHistory(props.callOpts());
    items.value = [];
    thumbs.value = {};
    activeId.value = null;
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (!activeId.value || e.isComposing || e.keyCode === 229) return;
  if (e.key === "ArrowLeft") {
    e.preventDefault();
    stepLightbox(-1);
  } else if (e.key === "ArrowRight") {
    e.preventDefault();
    stepLightbox(1);
  }
}

const unsubscribeDefaultAction = sol.ui.onDefaultAction((event) => {
  if (event.action === "escape" && activeId.value) {
    event.preventDefault();
    activeId.value = null;
  }
});

onMounted(() => {
  window.addEventListener("keydown", onKeyDown, true);
  void refresh();
});

onBeforeUnmount(() => {
  disposed = true;
  thumbObserver?.disconnect();
  thumbObserver = null;
  unsubscribeDefaultAction();
  window.removeEventListener("keydown", onKeyDown, true);
});

watch(
  () => props.refreshKey,
  () => {
    void refresh();
  },
);
</script>

<template>
  <div class="relative flex h-full w-full flex-col bg-background text-foreground">
    <!-- 轻量状态与操作条（避免与宿主标题栏形成双 Header） -->
    <div
      v-if="items.length > 0"
      class="flex items-center justify-between px-3.5 pt-2.5 pb-1 text-xs text-muted-foreground"
    >
      <div class="flex items-center gap-2 tabular-nums">
        <span>共 {{ items.length }} 项</span>
        <span>{{ formatBytes(totalBytes) }}</span>
      </div>
      <Button
        size="sm"
        variant="ghost"
        class="h-6 px-2 text-xs text-muted-foreground hover:text-destructive"
        :disabled="busy"
        @click="clearAll"
      >
        <Trash class="mr-1 size-3.5" />
        清空
      </Button>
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
      正在加载历史截屏...
    </div>

    <EmptyState
      v-else-if="items.length === 0"
      class="flex-1"
      title="暂无历史截屏"
      description="完成截图并复制、导出或贴图后会自动保存在这里"
    >
      <template #icon>
        <ImageIcon class="size-5" />
      </template>
    </EmptyState>

    <!-- 画廊网格 -->
    <ScrollArea v-else class="min-h-0 flex-1">
      <div ref="gridEl" class="p-3.5">
        <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
          <div
            v-for="item in items"
            :key="item.id"
            :data-history-id="item.id"
            class="group relative flex flex-col overflow-hidden rounded-xl border border-border bg-card shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-[140ms] hover:border-foreground/25 hover:shadow-[var(--shadow-popover)]"
          >
            <button
              type="button"
              class="relative aspect-[16/10] w-full overflow-hidden bg-muted/50"
              @click="openLightbox(item.id)"
            >
              <img
                v-if="thumbs[item.id]"
                :src="thumbs[item.id]"
                alt="历史截屏"
                class="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]"
              />
              <div v-else class="flex h-full w-full items-center justify-center">
                <ImageIcon class="size-6 text-muted-foreground/40" />
              </div>

              <!-- 悬停快捷操作遮罩 -->
              <div
                class="absolute inset-0 flex items-center justify-center gap-1.5 bg-black/45 opacity-0 backdrop-blur-[1px] transition-opacity group-hover:opacity-100"
              >
                <span
                  class="inline-flex size-8 items-center justify-center rounded-full bg-background/90 text-foreground shadow-sm"
                  title="查看大图"
                >
                  <ZoomIn class="size-4" />
                </span>
              </div>

              <span
                class="absolute bottom-1.5 left-1.5 rounded-md bg-black/65 px-1.5 py-0.5 font-mono text-xs text-white tabular-nums backdrop-blur-xs"
              >
                {{ item.width }}×{{ item.height }}
              </span>
            </button>

            <div class="flex items-center justify-between gap-1.5 px-2.5 py-1.5">
              <div class="min-w-0">
                <div class="truncate text-xs font-medium text-foreground/90 tabular-nums">
                  {{ formatTime(item.createdAt) }}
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
                  @click.stop="void removeItem(item.id)"
                >
                  <Trash class="size-3.5" />
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </ScrollArea>

    <!-- 大图灯箱预览 -->
    <div
      v-if="activeItem"
      class="absolute inset-0 z-30 flex flex-col bg-background/96 backdrop-blur-md"
    >
      <div class="flex items-center justify-between border-b border-border/70 px-4 py-2.5">
        <div class="flex items-center gap-2 text-xs text-muted-foreground">
          <span class="rounded-md bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
            PNG
          </span>
          <span class="font-mono text-foreground tabular-nums">
            {{ activeItem.width }} × {{ activeItem.height }}
          </span>
          <span class="tabular-nums">{{ formatBytes(activeItem.byteSize) }}</span>
          <span class="tabular-nums">{{ formatTime(activeItem.createdAt) }}</span>
        </div>
        <button
          type="button"
          title="返回列表 (Esc)"
          class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
          @click="activeId = null"
        >
          <X class="size-4" />
        </button>
      </div>

      <div class="relative flex min-h-0 flex-1 items-center justify-center p-4">
        <button
          v-if="items.length > 1"
          type="button"
          title="上一张"
          class="absolute left-3 z-10 inline-flex size-8 items-center justify-center rounded-full border border-border bg-background/85 text-foreground shadow-sm backdrop-blur-xs hover:bg-accent"
          @click="stepLightbox(-1)"
        >
          <CaretLeft class="size-4" />
        </button>

        <img
          v-if="activeDataUrl"
          :src="activeDataUrl"
          alt="截屏大图"
          class="max-h-full max-w-full rounded-lg border border-border/60 object-contain shadow-lg"
        />
        <span v-else class="text-xs text-muted-foreground">加载中...</span>

        <button
          v-if="items.length > 1"
          type="button"
          title="下一张"
          class="absolute right-3 z-10 inline-flex size-8 items-center justify-center rounded-full border border-border bg-background/85 text-foreground shadow-sm backdrop-blur-xs hover:bg-accent"
          @click="stepLightbox(1)"
        >
          <CaretRight class="size-4" />
        </button>
      </div>

      <div class="flex items-center justify-between border-t border-border/70 px-4 py-2.5">
        <span class="text-xs text-muted-foreground tabular-nums">
          {{ activeIndex + 1 }} / {{ items.length }}
        </span>
        <div class="flex items-center gap-2">
          <Button
            size="sm"
            variant="ghost"
            class="h-8 text-muted-foreground hover:text-destructive"
            :disabled="busy"
            @click="void removeItem(activeItem.id)"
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
