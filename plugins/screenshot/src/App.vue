<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import {
  freezeDisplay,
  sol,
  SolError,
  type AssetUrl,
  type CallOptions,
  type CaptureSource,
  type DisplayInfo,
  type InvocationContext,
  type OcrBlock,
} from "@sol/sdk";
import {
  TEXT_FONT_FAMILY,
  composeRegionPng,
  createMosaicCache,
  getAnnotationBounds,
  getAnnotationHandles,
  hitTestAnnotation,
  hitTestHandle,
  moveAnnotation,
  renderAnnotationsToCanvas,
  reshapeAnnotation,
  stitchVerticalImages,
  textLineHeight,
  type AnnotationHandle,
  type AnnotationHandleId,
  type AnnotationTool,
  type CanvasAnnotation,
  type MosaicStyle,
} from "./lib/annotations";
import {
  buildSnapWindows,
  clampDipRect,
  computeToolbarLayout,
  constrainPoint,
  findDisplayAtPoint,
  findSnapWindowAt,
  interpolateDipRect,
  isSameDipRect,
  matchDisplaySource,
  normalizeDragRect,
  resizeDipRect,
  toPhysicalRect,
  type DipRect,
  type Point,
  type ResizeDir,
  type SnapWindow,
} from "./lib/geometry";
import { SelectionBorder } from "@sol/ui";
import ActionToolbar from "./components/ActionToolbar.vue";
import HistoryPanel from "./components/HistoryPanel.vue";
import OcrPanel from "./components/OcrPanel.vue";
import OcrTextLayer from "./components/OcrTextLayer.vue";
import PinnedView from "./components/PinnedView.vue";
import ScrollPreviewStrip from "./components/ScrollPreviewStrip.vue";
import ScrollToolbar, { type ScrollMode, type ScrollPhase } from "./components/ScrollToolbar.vue";
import { saveScreenshotHistory } from "./lib/history";
import { isMac } from "./lib/platform";
import { copyScreenshots } from "./lib/batch";

type Phase = "selecting" | "editing" | "pinned" | "paused";
const pending = ref<string[]>([]);
const continuous = ref(false);

function discardBatch() {
  for (const id of pending.value) void sol.assets.release(id).catch(() => {});
  pending.value = [];
  continuous.value = false;
}

const commandMode = ref<"capture" | "history">("capture");
const historyRefreshKey = ref(0);

interface CapturedRegion {
  rect: DipRect;
  image: HTMLCanvasElement;
  scaleX: number;
  scaleY: number;
  ocrOffsetX: number;
  ocrOffsetY: number;
  ocrScaleX: number;
  ocrScaleY: number;
}

const context = shallowRef<InvocationContext | null>(null);
const phase = ref<Phase>("selecting");
const error = ref("");
const busy = ref(false);
const suppressOverlay = ref(true);
let frozenFrame: HTMLCanvasElement | null = null;
const vFrozenFrame = {
  mounted(el: HTMLElement) {
    if (frozenFrame) el.replaceChildren(frozenFrame);
  },
};

// Display & capture source
const display = ref<DisplayInfo | null>(null);
const displaySource = ref<CaptureSource | null>(null);
const viewportW = ref(window.innerWidth);
const viewportH = ref(window.innerHeight);
let lastOverlayBounds: { x: number; y: number; width: number; height: number } | null = null;
let allDisplays: DisplayInfo[] = [];
let allSources: CaptureSource[] = [];
let displaySourceMap = new Map<string, CaptureSource>();
let displayFrames = new Map<string, Promise<HTMLCanvasElement>>();
let displayWatchTimer: ReturnType<typeof setInterval> | null = null;
let displaySwitching = false;
const displaySwitchingMask = ref(false);

function waitPaintFrame(): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, 24);
    requestAnimationFrame(() => {
      clearTimeout(timer);
      resolve();
    });
  });
}

const capturedRegion = shallowRef<CapturedRegion | null>(null);
let captureSeq = 0;
let exiting = false;
let ignoreCursorActive = false;
let mosaicCache = createMosaicCache();

// Window snapping
const SNAP_DEBOUNCE_MS = 45;
const SNAP_TRANSITION_MS = 140;
const snapWindows = ref<SnapWindow[]>([]);
const hoveredSnap = ref<SnapWindow | null>(null);
const animatedSnapRect = ref<DipRect | null>(null);
let snapDebounceTimer: ReturnType<typeof setTimeout> | null = null;
let pendingSnap: SnapWindow | null = null;
let snapAnimFrame: number | null = null;

function stopSnapAnimation() {
  if (snapAnimFrame !== null) {
    cancelAnimationFrame(snapAnimFrame);
    snapAnimFrame = null;
  }
}

function clearSnapDebounce() {
  if (snapDebounceTimer) {
    clearTimeout(snapDebounceTimer);
    snapDebounceTimer = null;
  }
  pendingSnap = null;
}

function setHoveredSnapImmediate(next: SnapWindow | null) {
  clearSnapDebounce();
  stopSnapAnimation();
  hoveredSnap.value = next;
  animatedSnapRect.value = next
    ? { left: next.left, top: next.top, width: next.width, height: next.height }
    : null;
}

function animateHoveredSnapFrom(startRect: DipRect | null, next: SnapWindow | null) {
  clearSnapDebounce();
  hoveredSnap.value = next;
  stopSnapAnimation();
  if (!next) {
    animatedSnapRect.value = null;
    return;
  }
  const targetRect: DipRect = {
    left: next.left,
    top: next.top,
    width: next.width,
    height: next.height,
  };
  if (!startRect || isSameDipRect(startRect, targetRect)) {
    animatedSnapRect.value = targetRect;
    return;
  }
  animatedSnapRect.value = startRect;
  const startedAt = performance.now();
  const step = (now: number) => {
    if (phase.value !== "selecting" || dragMode.value) {
      snapAnimFrame = null;
      return;
    }
    const progress = (now - startedAt) / SNAP_TRANSITION_MS;
    if (progress >= 1) {
      animatedSnapRect.value = targetRect;
      snapAnimFrame = null;
      return;
    }
    animatedSnapRect.value = interpolateDipRect(startRect, targetRect, progress);
    snapAnimFrame = requestAnimationFrame(step);
  };
  snapAnimFrame = requestAnimationFrame(step);
}

function transitionHoveredSnap(next: SnapWindow | null) {
  if (isSameDipRect(hoveredSnap.value, next) && hoveredSnap.value?.title === next?.title) {
    return;
  }
  const startRect = animatedSnapRect.value
    ? { ...animatedSnapRect.value }
    : hoveredSnap.value
      ? {
          left: hoveredSnap.value.left,
          top: hoveredSnap.value.top,
          width: hoveredSnap.value.width,
          height: hoveredSnap.value.height,
        }
      : null;
  animateHoveredSnapFrom(startRect, next);
}

function scheduleHoveredSnap(next: SnapWindow | null) {
  if (isSameDipRect(hoveredSnap.value, next) && hoveredSnap.value?.title === next?.title) {
    clearSnapDebounce();
    return;
  }
  if (snapDebounceTimer && isSameDipRect(pendingSnap, next) && pendingSnap?.title === next?.title) {
    return;
  }
  clearSnapDebounce();
  pendingSnap = next;
  snapDebounceTimer = setTimeout(() => {
    const candidate = pendingSnap;
    snapDebounceTimer = null;
    pendingSnap = null;
    if (phase.value !== "selecting" || dragMode.value) return;
    transitionHoveredSnap(candidate);
  }, SNAP_DEBOUNCE_MS);
}

// Selection rect (DIP relative to display)
const activeRect = ref<DipRect | null>(null);
const drawBox = ref<DipRect | null>(null);
const dragMode = ref<
  | ""
  | "draw-selection"
  | "move-selection"
  | ResizeDir
  | "draw-annotation"
  | "move-annotation"
  | "reshape-annotation"
>("");
let dragStart: Point = { x: 0, y: 0 };
let dragOrigRect: DipRect | null = null;
let dragOrigAnnotation: CanvasAnnotation | null = null;
let dragAnnotationHandle: AnnotationHandleId | null = null;

// Annotation state & undo/redo snapshots
const annotationCanvas = ref<HTMLCanvasElement | null>(null);
const activeTool = ref<AnnotationTool>("select");
const activeColor = ref("#EF4444");
const strokeWidth = ref(4);
const fontSize = ref(18);
const fontWeight = ref<400 | 700>(400);
const shapeFilled = ref(false);
const mosaicStyle = ref<MosaicStyle>("pixelate");
const mosaicBrushSize = ref(24);
const nextStepNumber = ref(1);

const annotations = ref<CanvasAnnotation[]>([]);
const undoHistory = ref<CanvasAnnotation[][]>([]);
const redoHistory = ref<CanvasAnnotation[][]>([]);
const draftAnnotation = shallowRef<CanvasAnnotation | null>(null);

// Annotation selection & hover manipulation
const selectedAnnotationId = ref<string | null>(null);
const hoveredAnnotationId = ref<string | null>(null);
const hoverCursor = ref("");

// Inline text editor (supports creating new or editing existing text annotation)
const textEditor = ref<{
  x: number;
  y: number;
  value: string;
  editingId?: string;
} | null>(null);
const textInputRef = ref<HTMLDivElement | null>(null);
let textEditorOpening = false;

// Direct OCR text selection & optional full-text panel
const ocrActive = ref(false);
const ocrPanelOpen = ref(false);
const ocrLoading = ref(false);
const ocrText = ref("");
const ocrBlocks = ref<OcrBlock[]>([]);
const ocrError = ref("");

// Pinned mode
const pinnedDataUrl = ref("");
const pinnedBytes = shallowRef<Uint8Array | null>(null);
const pinnedBaseRect = ref<{ x: number; y: number; width: number; height: number } | null>(null);
const pinnedZoom = ref(1);
const pinnedOpacity = ref(1);

// Long screenshot (scroll capture) state
const scrollPhase = ref<ScrollPhase>("idle");
const scrollMode = ref<ScrollMode>("manual");
const scrollTaskId = ref("");
const scrollFrames = ref(0);
const scrollHeight = ref(0);
const scrollResultAssetId = ref("");
const scrollPreviewUrl = ref("");
const scrollPreviewBounds = ref<{ x: number; y: number; width: number; height: number } | null>(
  null,
);
const scrollStitchedImage = shallowRef<HTMLImageElement | null>(null);
let scrollAssetUrl: AssetUrl | null = null;
let scrollPollTimer: ReturnType<typeof setInterval> | null = null;

let idCounter = 0;
function nextId(): string {
  idCounter += 1;
  return `ann-${idCounter}`;
}

const callOpts = (): CallOptions => ({
  invocationId: context.value?.invocationId,
  signal: context.value?.signal,
});

const displayScale = computed(() => display.value?.scaleFactor || window.devicePixelRatio || 1);

const selectedAnnotation = computed<CanvasAnnotation | null>(() => {
  if (!selectedAnnotationId.value) return null;
  return annotations.value.find((item) => item.id === selectedAnnotationId.value) ?? null;
});

const selectedAnnotationHandles = computed<AnnotationHandle[]>(() =>
  selectedAnnotation.value ? getAnnotationHandles(selectedAnnotation.value) : [],
);

const selectedAnnotationBounds = computed<DipRect | null>(() =>
  selectedAnnotation.value ? getAnnotationBounds(selectedAnnotation.value) : null,
);

const hoveredAnnotationBounds = computed<DipRect | null>(() => {
  if (!hoveredAnnotationId.value || hoveredAnnotationId.value === selectedAnnotationId.value) {
    return null;
  }
  const found = annotations.value.find((item) => item.id === hoveredAnnotationId.value);
  return found ? getAnnotationBounds(found) : null;
});

const shownRect = computed<DipRect | null>(() => {
  if (displaySwitchingMask.value) return null;
  if (phase.value === "editing") return activeRect.value;
  if (dragMode.value === "draw-selection" && drawBox.value) return drawBox.value;
  if (phase.value === "selecting") return animatedSnapRect.value ?? hoveredSnap.value;
  return null;
});

const scaleX = computed(() => capturedRegion.value?.scaleX ?? displayScale.value);

const scaleY = computed(() => capturedRegion.value?.scaleY ?? displayScale.value);

const ocrScaleX = computed(() => capturedRegion.value?.ocrScaleX ?? displayScale.value);

const ocrScaleY = computed(() => capturedRegion.value?.ocrScaleY ?? displayScale.value);

const ocrOffsetX = computed(() => capturedRegion.value?.ocrOffsetX ?? 0);

const ocrOffsetY = computed(() => capturedRegion.value?.ocrOffsetY ?? 0);

const shownPhys = computed(() => {
  const target =
    phase.value === "selecting" && !drawBox.value ? hoveredSnap.value : shownRect.value;
  if (!target) return { width: 0, height: 0 };
  const s = displayScale.value;
  const maxW =
    displaySource.value?.bounds.width ||
    Math.round((display.value?.bounds.width || viewportW.value) * s);
  const maxH =
    displaySource.value?.bounds.height ||
    Math.round((display.value?.bounds.height || viewportH.value) * s);
  return toPhysicalRect(target, s, s, maxW, maxH);
});

const badgeStyle = computed(() => {
  const r = shownRect.value;
  if (!r) return {};
  const top = r.top >= 30 ? r.top - 28 : r.top + 8;
  const left = Math.max(8, Math.min(viewportW.value - 180, r.left));
  return { left: `${left}px`, top: `${top}px` };
});

const toolbarArea = computed<DipRect>(() => {
  const screen = display.value;
  if (!isMac || !screen) {
    return { left: 0, top: 0, width: viewportW.value, height: viewportH.value };
  }
  const { workArea, bounds } = screen;
  return {
    left: workArea.x - bounds.x,
    top: workArea.y - bounds.y,
    width: workArea.width,
    height: workArea.height,
  };
});

const toolbarLayout = computed(() => {
  const r = activeRect.value;
  if (!r) return { left: 12, top: 12, subBarAbove: false };
  return computeToolbarLayout(r, viewportW.value, viewportH.value, 572, 44, 42, toolbarArea.value);
});

const toolbarStyle = computed(() => {
  const rect = activeRect.value;
  const area = toolbarArea.value;
  const right = Math.min(rect ? rect.left + rect.width : 10, area.left + area.width - 10);
  return {
    transform: `translateX(max(${area.left}px, ${right - 10}px - 100%))`,
    top: `${toolbarLayout.value.top}px`,
  };
});

const scrollToolbarLayout = computed(() => {
  const r = activeRect.value;
  if (!r) return { left: 12, top: 12, width: 312, height: 42 };
  const w = scrollPhase.value === "ready" || scrollPhase.value === "paused" ? 312 : 224;
  const h = 42;
  const layout = computeToolbarLayout(
    r,
    viewportW.value,
    viewportH.value,
    w,
    h,
    0,
    toolbarArea.value,
  );
  return { left: layout.left, top: layout.top, width: w, height: h };
});

const scrollToolbarStyle = computed(() => ({
  left: `${scrollToolbarLayout.value.left}px`,
  top: `${scrollToolbarLayout.value.top}px`,
}));

const selectionCenterStyle = computed(() => {
  const r = activeRect.value;
  if (!r) return {};
  return {
    left: `${r.left + r.width / 2}px`,
    top: `${r.top + r.height / 2}px`,
    transform: "translate(-50%, -50%)",
  };
});

function showInlineToast(message: string) {
  void sol.ui.toast({ message, tone: "success" }).catch(() => {});
}

async function showToastAndExit(message: string, invId?: string) {
  if (invId && context.value?.invocationId !== invId) return;
  await sol.ui.toast({ message, tone: "success" }).catch(() => {});
  if (invId && context.value?.invocationId !== invId) return;
  await exitPlugin();
}

const selectionBoxCursor = computed(() => {
  if (phase.value !== "editing") return "crosshair";
  if (hoverCursor.value) return hoverCursor.value;
  if (activeTool.value === "select") return "move";
  if (activeTool.value === "text") return "text";
  return "crosshair";
});

const resizeHandles: { dir: ResizeDir; cls: string }[] = [
  { dir: "nw", cls: "-top-1.5 -left-1.5 cursor-nwse-resize" },
  { dir: "n", cls: "-top-1.5 left-1/2 -translate-x-1/2 cursor-ns-resize" },
  { dir: "ne", cls: "-top-1.5 -right-1.5 cursor-nesw-resize" },
  { dir: "e", cls: "top-1/2 -right-1.5 -translate-y-1/2 cursor-ew-resize" },
  { dir: "se", cls: "-right-1.5 -bottom-1.5 cursor-nwse-resize" },
  { dir: "s", cls: "-bottom-1.5 left-1/2 -translate-x-1/2 cursor-ns-resize" },
  { dir: "sw", cls: "-bottom-1.5 -left-1.5 cursor-nesw-resize" },
  { dir: "w", cls: "top-1/2 -left-1.5 -translate-y-1/2 cursor-ew-resize" },
];

function rectsEqual(a: DipRect, b: DipRect): boolean {
  return a.left === b.left && a.top === b.top && a.width === b.width && a.height === b.height;
}

function snapshotHistory() {
  undoHistory.value = [...undoHistory.value, annotations.value.map((a) => ({ ...a }))];
  redoHistory.value = [];
}

function releaseCapturedRegion() {
  capturedRegion.value = null;
  mosaicCache = createMosaicCache();
}

function closeOcr() {
  ocrActive.value = false;
  ocrPanelOpen.value = false;
  ocrLoading.value = false;
  ocrBlocks.value = [];
  ocrText.value = "";
  ocrError.value = "";
}

function redrawAnnotations() {
  const canvas = annotationCanvas.value;
  if (!canvas) return;
  const dpr = window.devicePixelRatio || 1;
  const region = capturedRegion.value;
  renderAnnotationsToCanvas(
    canvas,
    viewportW.value,
    viewportH.value,
    dpr,
    activeRect.value,
    annotations.value,
    draftAnnotation.value,
    {
      sourceImage: region?.image ?? null,
      sourceOrigin: region ? { x: region.rect.left, y: region.rect.top } : { x: 0, y: 0 },
      scaleX: region?.scaleX ?? displayScale.value,
      scaleY: region?.scaleY ?? displayScale.value,
      mosaicCache,
    },
  );
}

watch(
  [annotations, activeRect, viewportW, viewportH, capturedRegion],
  () => {
    redrawAnnotations();
  },
  { deep: true },
);
watch(draftAnnotation, () => {
  redrawAnnotations();
});

watch(activeTool, (tool) => {
  if (tool !== "select" && ocrActive.value) {
    closeOcr();
  }
  if (tool === "mosaic" && activeRect.value && !capturedRegion.value) {
    captureRegion();
  }
});

// Live update selected annotation when user adjusts style in sub-bar
function updateSelectedAnnotation(updater: (item: CanvasAnnotation) => CanvasAnnotation) {
  if (!selectedAnnotationId.value) return;
  const idx = annotations.value.findIndex((a) => a.id === selectedAnnotationId.value);
  if (idx < 0) return;
  snapshotHistory();
  const next = [...annotations.value];
  next[idx] = updater(next[idx]);
  annotations.value = next;
}

function onUpdateColor(val: string) {
  activeColor.value = val;
  updateSelectedAnnotation((item) => (item.kind === "mosaic" ? item : { ...item, color: val }));
}

function onUpdateStrokeWidth(val: number) {
  strokeWidth.value = val;
  updateSelectedAnnotation((item) =>
    item.kind === "rect" ||
    item.kind === "ellipse" ||
    item.kind === "arrow" ||
    item.kind === "line" ||
    item.kind === "pen" ||
    item.kind === "highlighter"
      ? { ...item, strokeWidth: val }
      : item,
  );
}

function onUpdateFontSize(val: number) {
  fontSize.value = val;
  updateSelectedAnnotation((item) => (item.kind === "text" ? { ...item, fontSize: val } : item));
}

function onUpdateFontWeight(val: 400 | 700) {
  fontWeight.value = val;
  updateSelectedAnnotation((item) => (item.kind === "text" ? { ...item, fontWeight: val } : item));
}

function onUpdateShapeFilled(val: boolean) {
  shapeFilled.value = val;
  updateSelectedAnnotation((item) =>
    item.kind === "rect" || item.kind === "ellipse" ? { ...item, filled: val } : item,
  );
}

function syncToolbarFromAnnotation(item: CanvasAnnotation) {
  if (item.kind !== "mosaic") activeColor.value = item.color;
  if (
    item.kind === "rect" ||
    item.kind === "ellipse" ||
    item.kind === "arrow" ||
    item.kind === "line" ||
    item.kind === "pen" ||
    item.kind === "highlighter"
  ) {
    strokeWidth.value = item.strokeWidth;
  }
  if (item.kind === "rect" || item.kind === "ellipse") {
    shapeFilled.value = Boolean(item.filled);
  }
  if (item.kind === "text") {
    fontSize.value = item.fontSize;
    fontWeight.value = item.fontWeight ?? 400;
  }
}

function applyScrollInteractiveRects(): void {
  if (scrollPhase.value !== "capturing") return;
  const tb = scrollToolbarLayout.value;
  const rects = [{ x: tb.left - 4, y: tb.top - 4, width: tb.width + 8, height: tb.height + 8 }];
  if (scrollPreviewBounds.value) {
    const pb = scrollPreviewBounds.value;
    rects.push({ x: pb.x - 4, y: pb.y - 4, width: pb.width + 8, height: pb.height + 8 });
  }
  ignoreCursorActive = true;
  void sol.window
    .setIgnoreCursorEvents(true, { forward: true, interactiveRects: rects })
    .catch(() => {});
}

function onScrollPreviewBoundsChange(bounds: {
  x: number;
  y: number;
  width: number;
  height: number;
}): void {
  scrollPreviewBounds.value = bounds;
  applyScrollInteractiveRects();
}

let scrollPolling = false;

function stopScrollPolling() {
  if (scrollPollTimer) {
    clearInterval(scrollPollTimer);
    scrollPollTimer = null;
  }
  scrollPolling = false;
}

function releaseScrollAsset() {
  scrollAssetUrl?.release();
  scrollAssetUrl = null;
  if (scrollResultAssetId.value) {
    void sol.assets.release(scrollResultAssetId.value).catch(() => {});
    scrollResultAssetId.value = "";
  }
  scrollPreviewUrl.value = "";
  scrollStitchedImage.value = null;
}

async function cancelActiveScrollTask() {
  stopScrollPolling();
  const id = scrollTaskId.value;
  scrollTaskId.value = "";
  if (id) {
    await sol.screen.scroll.cancel(id, callOpts()).catch(() => {});
  }
  if (ignoreCursorActive) {
    ignoreCursorActive = false;
    await sol.window.setIgnoreCursorEvents(false).catch(() => {});
  }
}

function resetScrollState() {
  stopScrollPolling();
  scrollPhase.value = "idle";
  scrollTaskId.value = "";
  scrollFrames.value = 0;
  scrollHeight.value = 0;
  releaseScrollAsset();
}

function resetAnnotations() {
  annotations.value = [];
  undoHistory.value = [];
  redoHistory.value = [];
  draftAnnotation.value = null;
  selectedAnnotationId.value = null;
  hoveredAnnotationId.value = null;
  hoverCursor.value = "";
  textEditor.value = null;
  nextStepNumber.value = 1;
  activeTool.value = "select";
  closeOcr();
  resetScrollState();
  releaseCapturedRegion();
}

function stopDisplayWatcher() {
  if (displayWatchTimer) {
    clearInterval(displayWatchTimer);
    displayWatchTimer = null;
  }
  displaySwitching = false;
}

function clearDisplaySession() {
  stopDisplayWatcher();
  displaySwitchingMask.value = false;
  setHoveredSnapImmediate(null);
  allDisplays = [];
  allSources = [];
  displaySourceMap.clear();
  displayFrames.clear();
}

async function exitPlugin() {
  if (exiting) return;
  exiting = true;
  stopDisplayWatcher();
  if (phase.value === "paused") await sol.window.setSkipTaskbar(true).catch(() => {});
  discardBatch();
  captureSeq += 1;
  busy.value = false;
  dragMode.value = "";
  dragOrigRect = null;
  dragOrigAnnotation = null;
  dragAnnotationHandle = null;
  error.value = "";
  // 立即隐藏覆盖层窗口（0ms 体感退出），再在后台清理内存与状态，避免先清 DOM 闪屏或卡顿
  try {
    await sol.window.hide().catch(async () => {
      await sol.window.close().catch(() => {});
    });
    suppressOverlay.value = true;
    await cancelActiveScrollTask();
    resetAnnotations();
    releaseScrollAsset();
    releaseCapturedRegion();
    clearDisplaySession();
    activeRect.value = null;
    hoveredSnap.value = null;
    snapWindows.value = [];
    displaySource.value = null;
    frozenFrame = null;
    drawBox.value = null;
    pinnedDataUrl.value = "";
    pinnedBytes.value = null;
    phase.value = "selecting";
  } finally {
    exiting = false;
  }
}

function loadHtmlImage(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("无法加载屏幕图像"));
    img.src = url;
  });
}

function ensureDisplayFrame(dispId: string, source: CaptureSource): Promise<HTMLCanvasElement> {
  const cached = displayFrames.get(dispId);
  if (cached) return cached;
  const promise = freezeDisplay(source, callOpts()).catch((cause) => {
    if (displayFrames.get(dispId) === promise) displayFrames.delete(dispId);
    throw cause;
  });
  displayFrames.set(dispId, promise);
  return promise;
}

async function prewarmOtherDisplays(initialId: string, seq: number) {
  for (const candidate of allDisplays) {
    if (seq !== captureSeq || phase.value !== "selecting") return;
    if (candidate.id === initialId || displayFrames.has(candidate.id)) continue;
    const source = displaySourceMap.get(candidate.id);
    if (!source) continue;
    try {
      await ensureDisplayFrame(candidate.id, source);
    } catch {
      // 某个副屏预冻失败时不阻断当前屏，光标移入时按需重试
    }
  }
}

async function activateDisplay(
  disp: DisplayInfo,
  cursor: Point | null,
  seq: number,
  initial = false,
) {
  const source = displaySourceMap.get(disp.id);
  if (!source) throw new Error("未找到可捕获的显示器");
  const wins = buildSnapWindows(disp, source, allSources, ["截图", "Screenshot"], 24);
  const canvas = await ensureDisplayFrame(disp.id, source);
  if (seq !== captureSeq || (!initial && (phase.value !== "selecting" || dragMode.value))) return;

  const sameBounds =
    !initial &&
    lastOverlayBounds !== null &&
    lastOverlayBounds.x === disp.bounds.x &&
    lastOverlayBounds.y === disp.bounds.y &&
    lastOverlayBounds.width === disp.bounds.width &&
    lastOverlayBounds.height === disp.bounds.height &&
    Math.abs(window.innerWidth - disp.bounds.width) <= 2 &&
    Math.abs(window.innerHeight - disp.bounds.height) <= 2;

  if (!initial && !sameBounds) {
    // 跨屏搬移前先退回纯暗色蒙版（与非活动屏伴随蒙版同色），防止旧屏冻帧被带到新屏闪烁一帧。
    displaySwitchingMask.value = true;
    setHoveredSnapImmediate(null);
    await nextTick();
    await waitPaintFrame();
    if (seq !== captureSeq || phase.value !== "selecting" || dragMode.value) {
      displaySwitchingMask.value = false;
      return;
    }
  }

  try {
    await sol.window.setAlwaysOnTop(true).catch(() => {});
    if (!sameBounds) {
      await sol.window.setBounds(disp.bounds).catch(() => {});
    }
    if (seq !== captureSeq || (!initial && (phase.value !== "selecting" || dragMode.value))) return;

    display.value = disp;
    displaySource.value = source;
    snapWindows.value = wins;
    lastOverlayBounds = { ...disp.bounds };
    frozenFrame = canvas;
    viewportW.value = disp.bounds.width || window.innerWidth;
    viewportH.value = disp.bounds.height || window.innerHeight;
    if (cursor && phase.value === "selecting" && !dragMode.value) {
      const localX = Math.max(0, Math.min(viewportW.value, cursor.x - disp.bounds.x));
      const localY = Math.max(0, Math.min(viewportH.value, cursor.y - disp.bounds.y));
      const target = findSnapWindowAt(wins, localX, localY);
      if (initial) {
        setHoveredSnapImmediate(target);
      } else {
        animateHoveredSnapFrom({ left: localX, top: localY, width: 0, height: 0 }, target);
      }
    } else {
      setHoveredSnapImmediate(null);
    }
    suppressOverlay.value = false;
  } finally {
    displaySwitchingMask.value = false;
  }
  await nextTick();
}

function startDisplayWatcher(seq: number) {
  stopDisplayWatcher();
  if (allDisplays.length <= 1) return;
  displayWatchTimer = setInterval(async () => {
    if (seq !== captureSeq || phase.value !== "selecting") {
      stopDisplayWatcher();
      return;
    }
    if (dragMode.value || displaySwitching || suppressOverlay.value) return;
    displaySwitching = true;
    try {
      const cursor = await sol.screen.getCursorPoint(callOpts()).catch(() => null);
      if (seq !== captureSeq || phase.value !== "selecting" || dragMode.value || !cursor) return;
      const target = findDisplayAtPoint(allDisplays, cursor);
      if (target && target.id !== display.value?.id && displaySourceMap.has(target.id)) {
        await activateDisplay(target, cursor, seq, false);
      }
    } catch {
      // ignore transient cursor/frame errors while switching screens
    } finally {
      displaySwitching = false;
    }
  }, 32);
}

watch(phase, (next) => {
  if (next === "selecting") {
    if (allDisplays.length > 1 && !suppressOverlay.value) {
      startDisplayWatcher(captureSeq);
    }
  } else {
    stopDisplayWatcher();
    clearSnapDebounce();
    stopSnapAnimation();
  }
});

async function initCapture() {
  const seq = ++captureSeq;
  clearDisplaySession();
  if (phase.value === "paused") {
    busy.value = true;
    try {
      await clearOverlaySurfaceForCapture();
      if (seq !== captureSeq) return;
      await sol.window.setSkipTaskbar(true);
    } catch {
      suppressOverlay.value = false;
      busy.value = false;
      void sol.ui.toast({ message: "无法恢复截图，请重试", tone: "error" });
      return;
    }
    if (seq !== captureSeq) return;
  }
  exiting = false;
  error.value = "";
  busy.value = false;
  dragMode.value = "";
  dragOrigRect = null;
  dragOrigAnnotation = null;
  dragAnnotationHandle = null;
  // 保持覆盖层透明直到吸附窗口与显示器边界就绪，一次性渲染到位，避免先全屏变暗再切出吸附框的闪屏
  suppressOverlay.value = true;
  phase.value = "selecting";
  activeRect.value = null;
  hoveredSnap.value = null;
  snapWindows.value = [];
  displaySource.value = null;
  drawBox.value = null;
  pinnedDataUrl.value = "";
  pinnedBytes.value = null;
  void cancelActiveScrollTask();
  if (ignoreCursorActive) {
    ignoreCursorActive = false;
    void sol.window.setIgnoreCursorEvents(false).catch(() => {});
  }
  resetAnnotations();

  try {
    // Single fast parallel round-trip (~5ms with lazy GraphicsCaptureItem)
    const [cursor, displays, srcList] = await Promise.all([
      sol.screen.getCursorPoint(callOpts()).catch(() => null),
      sol.screen.getDisplays(callOpts()).catch(() => [] as DisplayInfo[]),
      sol.screen.sources(callOpts()),
    ]);
    if (seq !== captureSeq) return;
    const resolvedDisplays = displays.length
      ? displays
      : [await sol.screen.getPrimaryDisplay(callOpts())];
    if (seq !== captureSeq) return;
    const physBoundsList = await Promise.all(
      resolvedDisplays.map((d) =>
        sol.screen.dipToScreenRect(d.bounds, callOpts()).catch(() => null),
      ),
    );
    if (seq !== captureSeq) return;

    allDisplays = resolvedDisplays;
    allSources = srcList;
    displaySourceMap = new Map();
    resolvedDisplays.forEach((d, index) => {
      const matched = matchDisplaySource(d, srcList, physBoundsList[index]);
      if (matched) displaySourceMap.set(d.id, matched);
    });

    const disp = findDisplayAtPoint(resolvedDisplays, cursor);
    if (!disp) throw new Error("未找到可捕获的显示器");

    // 同步冻结其余显示器（最多并发 2 路，匹配宿主图像处理信号量），避免仅冻结当前屏。
    if (resolvedDisplays.length > 1) {
      void prewarmOtherDisplays(disp.id, seq);
    }
    await activateDisplay(disp, cursor, seq, true);
    if (seq !== captureSeq) return;
    if (resolvedDisplays.length > 1) {
      startDisplayWatcher(seq);
    }
  } catch (cause) {
    if (seq !== captureSeq) return;
    const message = cause instanceof Error ? cause.message : String(cause);
    await sol.ui.toast({ message, tone: "error" }).catch(() => {});
    if (seq === captureSeq) await cancelSelection();
  }
}

function captureRegion(): CapturedRegion {
  const rect = activeRect.value;
  if (!rect || !frozenFrame) throw new Error("未选择截图区域");
  const existing = capturedRegion.value;
  if (existing && rectsEqual(existing.rect, rect)) return existing;

  const s = displayScale.value;
  const { x, y, width, height } = toPhysicalRect(rect, s, s, frozenFrame.width, frozenFrame.height);
  const image = document.createElement("canvas");
  image.width = width;
  image.height = height;
  image.getContext("2d")!.drawImage(frozenFrame, x, y, width, height, 0, 0, width, height);
  releaseCapturedRegion();
  capturedRegion.value = {
    rect: { ...rect },
    image,
    scaleX: width / Math.max(1, rect.width),
    scaleY: height / Math.max(1, rect.height),
    ocrOffsetX: x / s - rect.left,
    ocrOffsetY: y / s - rect.top,
    ocrScaleX: s,
    ocrScaleY: s,
  };
  return capturedRegion.value;
}

function commitAnnotation(item: CanvasAnnotation) {
  snapshotHistory();
  annotations.value = [...annotations.value, item];
  selectedAnnotationId.value = item.id;
}

function deleteSelectedAnnotation() {
  if (!selectedAnnotationId.value) return;
  snapshotHistory();
  annotations.value = annotations.value.filter((a) => a.id !== selectedAnnotationId.value);
  selectedAnnotationId.value = null;
  hoveredAnnotationId.value = null;
  hoverCursor.value = "";
}

function undo() {
  if (undoHistory.value.length === 0) return;
  const previous = undoHistory.value[undoHistory.value.length - 1];
  undoHistory.value = undoHistory.value.slice(0, -1);
  redoHistory.value = [...redoHistory.value, annotations.value.map((a) => ({ ...a }))];
  annotations.value = previous;
  if (
    selectedAnnotationId.value &&
    !annotations.value.some((a) => a.id === selectedAnnotationId.value)
  ) {
    selectedAnnotationId.value = null;
  }
}

function redo() {
  if (redoHistory.value.length === 0) return;
  const next = redoHistory.value[redoHistory.value.length - 1];
  redoHistory.value = redoHistory.value.slice(0, -1);
  undoHistory.value = [...undoHistory.value, annotations.value.map((a) => ({ ...a }))];
  annotations.value = next;
}

function openTextEditor(x: number, y: number, initialValue = "", editingId?: string) {
  textEditorOpening = true;
  textEditor.value = { x, y, value: initialValue, editingId };
  void nextTick(() => {
    requestAnimationFrame(() => {
      const el = textInputRef.value;
      if (el) {
        el.innerText = initialValue;
        el.focus();
        if (initialValue) {
          const range = document.createRange();
          range.selectNodeContents(el);
          const sel = window.getSelection();
          sel?.removeAllRanges();
          sel?.addRange(range);
        }
      }
      textEditorOpening = false;
    });
  });
}

function commitTextEditor() {
  if (!textEditor.value || textEditorOpening) return;
  const el = textInputRef.value;
  const elRect = el?.getBoundingClientRect();
  const rawValue = (el ? el.innerText : textEditor.value.value)
    .replace(/\r\n/g, "\n")
    .replace(/\n$/, "");
  const { x, y, editingId } = textEditor.value;
  const commitX = elRect ? elRect.left + 1 : x;
  const commitY = elRect ? elRect.top + 1 : y;
  textEditor.value = null;
  if (editingId) {
    snapshotHistory();
    if (!rawValue.trim()) {
      annotations.value = annotations.value.filter((a) => a.id !== editingId);
      if (selectedAnnotationId.value === editingId) selectedAnnotationId.value = null;
    } else {
      annotations.value = annotations.value.map((a) =>
        a.id === editingId && a.kind === "text"
          ? {
              ...a,
              x: commitX,
              y: commitY,
              text: rawValue,
              color: activeColor.value,
              fontSize: fontSize.value,
              fontWeight: fontWeight.value,
            }
          : a,
      );
      selectedAnnotationId.value = editingId;
    }
    return;
  }
  if (rawValue.trim()) {
    commitAnnotation({
      id: nextId(),
      kind: "text",
      x: commitX,
      y: commitY,
      text: rawValue,
      color: activeColor.value,
      fontSize: fontSize.value,
      fontWeight: fontWeight.value,
    });
  }
}

function onTextEditorKeyDown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    textEditor.value = null;
    return;
  }
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    e.stopPropagation();
    textEditorOpening = false;
    commitTextEditor();
  }
}

function isPointInsideRect(p: Point, r: DipRect): boolean {
  return p.x >= r.left && p.x <= r.left + r.width && p.y >= r.top && p.y <= r.top + r.height;
}

function onPointerDown(e: PointerEvent) {
  if (busy.value || e.button !== 0 || phase.value === "pinned") return;
  if (
    scrollPhase.value === "waiting" ||
    scrollPhase.value === "capturing" ||
    scrollPhase.value === "paused"
  ) {
    return;
  }

  if (textEditor.value) {
    textEditorOpening = false;
    commitTextEditor();
  }

  const pt: Point = { x: e.clientX, y: e.clientY };
  dragStart = pt;

  if (phase.value === "editing" && activeRect.value) {
    const target = e.target as HTMLElement | null;
    const dir = target?.dataset?.dir as ResizeDir | undefined;
    if (dir) {
      selectedAnnotationId.value = null;
      dragMode.value = dir;
      dragOrigRect = { ...activeRect.value };
      return;
    }

    if (isPointInsideRect(pt, activeRect.value)) {
      // 1. Check if grabbing a reshape handle on the currently selected annotation
      if (selectedAnnotation.value) {
        const handle = hitTestHandle(selectedAnnotation.value, pt, 10);
        if (handle) {
          snapshotHistory();
          dragMode.value = "reshape-annotation";
          dragOrigAnnotation = { ...selectedAnnotation.value };
          dragAnnotationHandle = handle.id;
          return;
        }
      }

      // 2. Check if clicking an existing annotation to select & move it
      const hit = hitTestAnnotation(annotations.value, pt);
      if (
        hit &&
        (activeTool.value === "select" ||
          (activeTool.value !== "pen" &&
            activeTool.value !== "highlighter" &&
            activeTool.value !== "mosaic"))
      ) {
        selectedAnnotationId.value = hit.id;
        syncToolbarFromAnnotation(hit);
        snapshotHistory();
        dragMode.value = "move-annotation";
        dragOrigAnnotation = { ...hit };
        return;
      }

      // Clicking empty space clears annotation selection
      selectedAnnotationId.value = null;

      if (activeTool.value === "select") {
        dragMode.value = "move-selection";
        dragOrigRect = { ...activeRect.value };
        return;
      }

      if (activeTool.value === "step") {
        commitAnnotation({
          id: nextId(),
          kind: "step",
          x: pt.x,
          y: pt.y,
          number: nextStepNumber.value,
          color: activeColor.value,
          radius: 13,
        });
        nextStepNumber.value += 1;
        return;
      }

      if (activeTool.value === "text") {
        e.preventDefault();
        e.stopPropagation();
        openTextEditor(pt.x, pt.y);
        return;
      }

      // Start drawing new annotation
      dragMode.value = "draw-annotation";
      if (activeTool.value === "pen" || activeTool.value === "highlighter") {
        draftAnnotation.value = {
          id: nextId(),
          kind: activeTool.value,
          points: [pt],
          color: activeColor.value,
          strokeWidth: strokeWidth.value,
        };
      } else if (activeTool.value === "mosaic") {
        draftAnnotation.value = {
          id: nextId(),
          kind: "mosaic",
          mode: mosaicStyle.value,
          points: [pt],
          brushSize: mosaicBrushSize.value,
          blockSize: 10,
        };
      } else if (activeTool.value === "arrow" || activeTool.value === "line") {
        draftAnnotation.value = {
          id: nextId(),
          kind: activeTool.value,
          from: pt,
          to: pt,
          color: activeColor.value,
          strokeWidth: strokeWidth.value,
        };
      } else if (activeTool.value === "rect" || activeTool.value === "ellipse") {
        draftAnnotation.value = {
          id: nextId(),
          kind: activeTool.value,
          x: pt.x,
          y: pt.y,
          width: 0,
          height: 0,
          color: activeColor.value,
          strokeWidth: strokeWidth.value,
          filled: shapeFilled.value,
        };
      }
      return;
    }

    selectedAnnotationId.value = null;
    return;
  }

  // Selecting phase -> prepare potential drag selection (keep hoveredSnap visible until drag threshold)
  clearSnapDebounce();
  stopSnapAnimation();
  dragMode.value = "draw-selection";
  drawBox.value = null;
}

function onPointerMove(e: PointerEvent) {
  if (phase.value === "pinned") return;
  const pt: Point = { x: e.clientX, y: e.clientY };

  if (phase.value === "selecting" && !dragMode.value) {
    scheduleHoveredSnap(findSnapWindowAt(snapWindows.value, pt.x, pt.y));
    return;
  }

  // Waiting for cursor to enter selection area to begin auto-scroll
  if (
    scrollPhase.value === "waiting" &&
    scrollMode.value === "auto" &&
    activeRect.value &&
    isPointInsideRect(pt, activeRect.value)
  ) {
    void startScrollCapture();
    return;
  }

  // Hover detection over existing annotations & handles
  if (
    phase.value === "editing" &&
    scrollPhase.value === "idle" &&
    !dragMode.value &&
    activeRect.value &&
    !ocrActive.value
  ) {
    if (isPointInsideRect(pt, activeRect.value)) {
      if (selectedAnnotation.value) {
        const handle = hitTestHandle(selectedAnnotation.value, pt, 10);
        if (handle) {
          hoverCursor.value = handle.cursor;
          hoveredAnnotationId.value = selectedAnnotation.value.id;
          return;
        }
      }
      const hit = hitTestAnnotation(annotations.value, pt);
      if (
        hit &&
        activeTool.value !== "pen" &&
        activeTool.value !== "highlighter" &&
        activeTool.value !== "mosaic"
      ) {
        hoveredAnnotationId.value = hit.id;
        hoverCursor.value = "move";
        return;
      }
    }
    hoveredAnnotationId.value = null;
    hoverCursor.value = "";
    return;
  }

  if (dragMode.value === "draw-selection") {
    if (drawBox.value || Math.hypot(pt.x - dragStart.x, pt.y - dragStart.y) >= 5) {
      drawBox.value = normalizeDragRect(dragStart, pt);
    }
    return;
  }

  if (dragMode.value === "move-annotation" && dragOrigAnnotation) {
    const dx = pt.x - dragStart.x;
    const dy = pt.y - dragStart.y;
    const updated = moveAnnotation(dragOrigAnnotation, dx, dy);
    annotations.value = annotations.value.map((a) => (a.id === updated.id ? updated : a));
    return;
  }

  if (dragMode.value === "reshape-annotation" && dragOrigAnnotation && dragAnnotationHandle) {
    const updated = reshapeAnnotation(
      dragOrigAnnotation,
      dragAnnotationHandle,
      dragStart,
      pt,
      viewportW.value,
      viewportH.value,
      e.shiftKey,
    );
    annotations.value = annotations.value.map((a) => (a.id === updated.id ? updated : a));
    return;
  }

  if (dragMode.value === "move-selection" && dragOrigRect) {
    const dx = pt.x - dragStart.x;
    const dy = pt.y - dragStart.y;
    if (capturedRegion.value) releaseCapturedRegion();
    if (ocrActive.value) closeOcr();
    activeRect.value = clampDipRect(
      {
        ...dragOrigRect,
        left: dragOrigRect.left + dx,
        top: dragOrigRect.top + dy,
      },
      viewportW.value,
      viewportH.value,
    );
    return;
  }

  if (
    dragMode.value &&
    dragMode.value !== "draw-annotation" &&
    dragOrigRect &&
    phase.value === "editing"
  ) {
    if (capturedRegion.value) releaseCapturedRegion();
    if (ocrActive.value) closeOcr();
    activeRect.value = resizeDipRect(
      dragOrigRect,
      dragMode.value as ResizeDir,
      pt.x - dragStart.x,
      pt.y - dragStart.y,
      viewportW.value,
      viewportH.value,
    );
    return;
  }

  if (dragMode.value === "draw-annotation" && draftAnnotation.value) {
    const draft = draftAnnotation.value;
    if (draft.kind === "pen" || draft.kind === "highlighter" || draft.kind === "mosaic") {
      draft.points.push(pt);
      redrawAnnotations();
    } else if (draft.kind === "arrow" || draft.kind === "line") {
      draft.to = e.shiftKey ? constrainPoint(draft.from, pt, "angle") : pt;
      redrawAnnotations();
    } else if (draft.kind === "rect" || draft.kind === "ellipse") {
      const end = e.shiftKey ? constrainPoint(dragStart, pt, "box") : pt;
      const box = normalizeDragRect(dragStart, end);
      draft.x = box.left;
      draft.y = box.top;
      draft.width = box.width;
      draft.height = box.height;
      redrawAnnotations();
    }
  }
}

function onPointerUp(e: PointerEvent) {
  if (e.button !== 0) return;

  if (dragMode.value === "move-annotation" || dragMode.value === "reshape-annotation") {
    const movedDist = Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y);
    if (movedDist < 2 && undoHistory.value.length > 0) {
      // No actual movement occurred -> discard redundant history snapshot
      undoHistory.value = undoHistory.value.slice(0, -1);
    }
    dragMode.value = "";
    dragOrigAnnotation = null;
    dragAnnotationHandle = null;
    return;
  }

  if (dragMode.value === "draw-annotation") {
    dragMode.value = "";
    const draft = draftAnnotation.value;
    draftAnnotation.value = null;
    if (draft) {
      const valid =
        draft.kind === "pen" || draft.kind === "highlighter" || draft.kind === "mosaic"
          ? draft.points.length >= 1
          : draft.kind === "arrow" || draft.kind === "line"
            ? Math.hypot(draft.to.x - draft.from.x, draft.to.y - draft.from.y) >= 4
            : draft.kind === "rect" || draft.kind === "ellipse"
              ? draft.width >= 4 && draft.height >= 4
              : true;
      if (valid) {
        commitAnnotation(draft);
      }
    }
    return;
  }

  if (phase.value === "editing") {
    dragMode.value = "";
    dragOrigRect = null;
    return;
  }

  if (dragMode.value !== "draw-selection") return;
  dragMode.value = "";

  const dist = Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y);
  const snapTarget =
    !drawBox.value && dist < 5
      ? (findSnapWindowAt(snapWindows.value, e.clientX, e.clientY) ?? hoveredSnap.value)
      : null;
  if (snapTarget) {
    activeRect.value = clampDipRect(snapTarget, viewportW.value, viewportH.value);
    phase.value = "editing";
    drawBox.value = null;
    return;
  }

  if (drawBox.value && drawBox.value.width >= 8 && drawBox.value.height >= 8) {
    activeRect.value = clampDipRect(drawBox.value, viewportW.value, viewportH.value);
    phase.value = "editing";
  }
  drawBox.value = null;
}

function onSelectionDoubleClick(e: MouseEvent) {
  if (phase.value !== "editing" || ocrActive.value) return;
  const pt: Point = { x: e.clientX, y: e.clientY };
  const hit = hitTestAnnotation(annotations.value, pt);
  if (hit && hit.kind === "text") {
    // Double-click existing text annotation to edit it in place
    syncToolbarFromAnnotation(hit);
    openTextEditor(hit.x, hit.y, hit.text, hit.id);
    return;
  }
  if (activeTool.value === "select" && !hit) {
    void confirmAndCopy();
  }
}

async function renderSelectionPng(includeAnnotations = true): Promise<{
  bytes: Uint8Array;
  width: number;
  height: number;
  dataUrl: string;
}> {
  textEditorOpening = false;
  commitTextEditor();
  if (!activeRect.value) {
    throw new Error("未选择截图区域");
  }
  const region = captureRegion();
  return composeRegionPng(
    region.image,
    activeRect.value,
    includeAnnotations ? annotations.value : [],
    mosaicCache,
  );
}

async function clearOverlaySurfaceForCapture(): Promise<void> {
  suppressOverlay.value = true;
  await nextTick();
  // 等待 WebView2 将透明空帧提交给 DWM，避免出现虚线框/工具栏残影，同时避免 hide->show 闪屏
  await new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, 48);
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        clearTimeout(timer);
        resolve();
      });
    });
  });
  await new Promise((r) => setTimeout(r, 16));
}

async function restoreOverlayAfterCapture(): Promise<void> {
  suppressOverlay.value = false;
  await sol.window.show().catch(() => {});
}

async function pauseBatch(seq: number) {
  if (!display.value) throw new Error("未找到显示器");
  const { x, y, width } = display.value.bounds;
  // 小窗期间释放覆盖层快捷键，让原应用正常接收键盘输入。
  await sol.window.setSkipTaskbar(false);
  try {
    await sol.window.setBounds({
      x: Math.round(x + width / 2 - 150),
      y: y + 16,
      width: 300,
      height: 48,
    });
  } catch (cause) {
    await sol.window.setSkipTaskbar(true).catch(() => {});
    throw cause;
  }
  if (seq !== captureSeq) return;
  lastOverlayBounds = null;
  continuous.value = true;
  resetAnnotations();
  dragMode.value = "";
  drawBox.value = null;
  activeRect.value = null;
  frozenFrame = null;
  phase.value = "paused";
  suppressOverlay.value = false;
}

async function cancelSelection() {
  if (phase.value === "paused" || busy.value) return;
  if (!continuous.value && !pending.value.length) return exitPlugin();
  const seq = captureSeq;
  busy.value = true;
  try {
    await pauseBatch(seq);
  } catch (cause) {
    if (seq === captureSeq) error.value = String(cause);
  } finally {
    if (seq === captureSeq) busy.value = false;
  }
}

async function confirmAndCopy() {
  if (busy.value) return;
  if (!activeRect.value && !pending.value.length) return exitPlugin();
  const keepGoing = continuous.value && phase.value === "editing";
  const seq = captureSeq;
  const invId = context.value?.invocationId;
  const opts = callOpts();
  busy.value = true;
  selectedAnnotationId.value = null;
  try {
    if (!activeRect.value) {
      await copyScreenshots(sol.clipboard, pending.value, opts);
      await showToastAndExit(`已复制 ${pending.value.length} 张截图`, invId);
      return;
    }
    textEditorOpening = false;
    commitTextEditor();
    const rendered = await renderSelectionPng();
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: rendered.bytes },
      opts,
    );
    const ids = [...pending.value, asset.assetId];
    try {
      if (context.value?.invocationId !== invId || exiting) return;
      if (keepGoing) {
        await pauseBatch(seq);
        if (seq !== captureSeq) return;
        pending.value = ids;
      } else {
        await copyScreenshots(sol.clipboard, ids, opts);
      }
      await saveScreenshotHistory(
        rendered.dataUrl,
        rendered.width,
        rendered.height,
        rendered.bytes.byteLength,
        opts,
      ).catch((cause) => {
        void sol.ui
          .toast({
            message: `截图历史保存失败：${cause instanceof Error ? cause.message : String(cause)}`,
            tone: "error",
          })
          .catch(() => {});
      });
      if (!keepGoing) {
        await showToastAndExit(
          ids.length > 1 ? `已复制 ${ids.length} 张截图` : "已复制到剪贴板",
          invId,
        );
      }
    } finally {
      if (!pending.value.includes(asset.assetId))
        void sol.assets.release(asset.assetId).catch(() => {});
    }
  } catch (cause) {
    if (context.value?.invocationId === invId) {
      suppressOverlay.value = false;
      error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
      if (phase.value === "paused") void sol.ui.toast({ message: error.value, tone: "error" });
    }
  } finally {
    if (context.value?.invocationId === invId) {
      busy.value = false;
    }
  }
}

async function saveScreenshot() {
  if (continuous.value || pending.value.length) return;
  if (busy.value || !activeRect.value) return;
  const invId = context.value?.invocationId;
  const opts = callOpts();
  busy.value = true;
  selectedAnnotationId.value = null;
  try {
    textEditorOpening = false;
    commitTextEditor();
    const rendered = await renderSelectionPng();
    await sol.window.hide();
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: rendered.bytes },
      opts,
    );
    const stamp = new Date().toISOString().replace(/[-:]/g, "").replace("T", "-").slice(0, 15);
    let res;
    try {
      res = await sol.assets.export(
        asset.assetId,
        { suggestedName: `Sol-screenshot-${stamp}.png`, format: "png" },
        opts,
      );
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
    if (res.saved) {
      await saveScreenshotHistory(
        rendered.dataUrl,
        rendered.width,
        rendered.height,
        rendered.bytes.byteLength,
        opts,
      ).catch((cause) => {
        void sol.ui
          .toast({
            message: `截图历史保存失败：${cause instanceof Error ? cause.message : String(cause)}`,
            tone: "error",
          })
          .catch(() => {});
      });
      await showToastAndExit("截图已保存", invId);
    } else if (context.value?.invocationId === invId) {
      await restoreOverlayAfterCapture();
    }
  } catch (cause) {
    if (context.value?.invocationId === invId) {
      await restoreOverlayAfterCapture();
      error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
    }
  } finally {
    if (context.value?.invocationId === invId) {
      busy.value = false;
    }
  }
}

async function toggleOcr() {
  if (!activeRect.value || ocrLoading.value) return;
  if (ocrActive.value) {
    closeOcr();
    return;
  }
  activeTool.value = "select";
  selectedAnnotationId.value = null;
  ocrActive.value = true;
  ocrLoading.value = true;
  ocrError.value = "";
  ocrText.value = "";
  ocrBlocks.value = [];

  try {
    const { bytes } = await renderSelectionPng(false);
    const asset = await sol.assets.createImage({ mimeType: "image/png", bytes }, callOpts());
    try {
      const result = await sol.ocr.recognize(asset.assetId, {}, callOpts());
      ocrText.value = result.text || "";
      ocrBlocks.value = result.blocks || [];
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
  } catch (cause) {
    ocrError.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    ocrLoading.value = false;
  }
}

function enterScrollMode() {
  if (continuous.value || pending.value.length) return;
  if (!activeRect.value) return;
  textEditorOpening = false;
  commitTextEditor();
  closeOcr();
  selectedAnnotationId.value = null;
  hoveredAnnotationId.value = null;
  hoverCursor.value = "";
  activeTool.value = "select";
  releaseScrollAsset();
  scrollFrames.value = 0;
  scrollHeight.value = 0;
  scrollPhase.value = "ready";
}

function beginScrollWaiting() {
  if (!activeRect.value || busy.value) return;
  const physH = Math.round(activeRect.value.height * scaleY.value);
  if (physH < 64) {
    error.value = "长截图选区高度至少需要 64 像素，请拉大选区后重试";
    return;
  }
  error.value = "";
  scrollPhase.value = "waiting";
  // Manual mode starts listening immediately so user can scroll right away
  if (scrollMode.value === "manual") {
    void startScrollCapture();
  }
}

async function startScrollCapture() {
  if (scrollPhase.value !== "waiting" || !activeRect.value || !displaySource.value) return;
  scrollPhase.value = "capturing";
  error.value = "";

  try {
    const src = displaySource.value;
    const localPhys = toPhysicalRect(
      activeRect.value,
      scaleX.value,
      scaleY.value,
      src.bounds.width,
      src.bounds.height,
    );
    const inset = Math.max(2, Math.ceil(2 * scaleX.value));
    const physRect = {
      x: src.bounds.x + localPhys.x + inset,
      y: src.bounds.y + localPhys.y + inset,
      width: Math.max(16, localPhys.width - inset * 2),
      height: Math.max(64, localPhys.height - inset * 2),
    };

    const tb = scrollToolbarLayout.value;
    ignoreCursorActive = true;
    await sol.window
      .setIgnoreCursorEvents(true, {
        forward: true,
        interactiveRects: [
          { x: tb.left - 4, y: tb.top - 4, width: tb.width + 8, height: tb.height + 8 },
        ],
      })
      .catch(() => {});
    // Let WebView2 hide the hint pill and apply WS_EX_TRANSPARENT before frame 1 is captured
    await new Promise((resolve) => setTimeout(resolve, 60));

    const selection = await sol.screen.createSelection(
      { sourceId: src.id, mode: "region", rect: physRect },
      callOpts(),
    );
    const state = await sol.screen.scroll.start({ selection, mode: scrollMode.value }, callOpts());
    scrollTaskId.value = state.taskId;
    scrollFrames.value = Math.max(scrollFrames.value, state.capturedFrames);
    scrollHeight.value = Math.max(scrollHeight.value, state.height);
    if (state.previewDataUrl && !scrollStitchedImage.value) {
      scrollPreviewUrl.value = state.previewDataUrl;
    }

    stopScrollPolling();
    scrollPollTimer = setInterval(async () => {
      if (scrollPolling || !scrollTaskId.value) return;
      scrollPolling = true;
      try {
        const cur = await sol.screen.scroll.get(scrollTaskId.value, callOpts());
        scrollFrames.value = cur.capturedFrames;
        scrollHeight.value = cur.height;
        if (cur.previewDataUrl && (!scrollStitchedImage.value || cur.capturedFrames > 1)) {
          scrollPreviewUrl.value = cur.previewDataUrl;
        }
        if (cur.state === "completed") {
          void finishScrollPass();
        } else if (cur.state === "failed" || cur.state === "cancelled") {
          stopScrollPolling();
          scrollTaskId.value = "";
          if (ignoreCursorActive) {
            ignoreCursorActive = false;
            await sol.window.setIgnoreCursorEvents(false).catch(() => {});
          }
          if (cur.error) {
            error.value = `长截图异常：${cur.error}`;
          }
          scrollPhase.value = scrollResultAssetId.value ? "paused" : "ready";
        }
      } catch {
        // Ignore transient poll errors
      } finally {
        scrollPolling = false;
      }
    }, 240);
  } catch (cause) {
    stopScrollPolling();
    scrollTaskId.value = "";
    if (ignoreCursorActive) {
      ignoreCursorActive = false;
      await sol.window.setIgnoreCursorEvents(false).catch(() => {});
    }
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
    scrollPhase.value = scrollResultAssetId.value ? "paused" : "ready";
  }
}

async function finishScrollPass(): Promise<string | null> {
  if (busy.value) return scrollResultAssetId.value || null;
  const taskId = scrollTaskId.value;
  stopScrollPolling();
  scrollTaskId.value = "";
  if (ignoreCursorActive) {
    ignoreCursorActive = false;
    await sol.window.setIgnoreCursorEvents(false).catch(() => {});
  }

  if (!taskId) {
    scrollPhase.value = scrollResultAssetId.value ? "paused" : "ready";
    return scrollResultAssetId.value || null;
  }

  busy.value = true;
  let tempAssetId: string | null = null;
  let tempAssetUrl: AssetUrl | null = null;
  let nextCombinedAssetId: string | null = null;
  let nextCombinedUrl: AssetUrl | null = null;
  try {
    const imgInput = await sol.screen.scroll.finish(taskId, callOpts());
    tempAssetId = imgInput.assetId;
    tempAssetUrl = await sol.assets.getUrl(imgInput.assetId, callOpts());
    const nextImg = await loadHtmlImage(tempAssetUrl.url);

    if (scrollStitchedImage.value) {
      // Stitch continuation pass onto previous long screenshot
      const combined = await stitchVerticalImages(scrollStitchedImage.value, nextImg);
      const combinedAsset = await sol.assets.createImage(
        { mimeType: "image/png", bytes: combined.bytes },
        callOpts(),
      );
      nextCombinedAssetId = combinedAsset.assetId;
      nextCombinedUrl = await sol.assets.getUrl(combinedAsset.assetId, callOpts());
      const combinedImg = await loadHtmlImage(nextCombinedUrl.url);

      releaseScrollAsset();
      scrollResultAssetId.value = nextCombinedAssetId;
      scrollAssetUrl = nextCombinedUrl;
      scrollPreviewUrl.value = nextCombinedUrl.url;
      scrollStitchedImage.value = combinedImg;
      scrollHeight.value = combined.height;
      nextCombinedAssetId = null;
      nextCombinedUrl = null;
    } else {
      releaseScrollAsset();
      scrollResultAssetId.value = tempAssetId;
      scrollAssetUrl = tempAssetUrl;
      scrollPreviewUrl.value = tempAssetUrl.url;
      scrollStitchedImage.value = nextImg;
      scrollHeight.value = imgInput.height ?? nextImg.naturalHeight;
      tempAssetId = null;
      tempAssetUrl = null;
    }

    scrollPhase.value = "paused";
    return scrollResultAssetId.value;
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
    scrollPhase.value = scrollResultAssetId.value ? "paused" : "ready";
    return scrollResultAssetId.value || null;
  } finally {
    tempAssetUrl?.release();
    if (tempAssetId) void sol.assets.release(tempAssetId).catch(() => {});
    nextCombinedUrl?.release();
    if (nextCombinedAssetId) void sol.assets.release(nextCombinedAssetId).catch(() => {});
    busy.value = false;
  }
}

async function stopScroll() {
  if (scrollPhase.value === "waiting") {
    scrollPhase.value = scrollResultAssetId.value ? "paused" : "ready";
    return;
  }
  await finishScrollPass();
}

function bytesToPngDataUrl(bytes: Uint8Array): string {
  const chunks: string[] = [];
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    chunks.push(String.fromCharCode(...bytes.subarray(i, i + step)));
  }
  return `data:image/png;base64,${btoa(chunks.join(""))}`;
}

async function persistScrollHistory(assetId: string) {
  try {
    const bytes = await sol.assets.read(assetId, callOpts());
    const width = scrollStitchedImage.value?.naturalWidth ?? 0;
    const height = scrollStitchedImage.value?.naturalHeight ?? scrollHeight.value;
    await saveScreenshotHistory(
      bytesToPngDataUrl(bytes),
      width,
      height,
      bytes.byteLength,
      callOpts(),
    );
  } catch (cause) {
    void sol.ui
      .toast({
        message: `长截图历史保存失败：${cause instanceof Error ? cause.message : String(cause)}`,
        tone: "error",
      })
      .catch(() => {});
  }
}

async function confirmScrollCopy() {
  if (busy.value) return;
  let assetId: string | null = scrollResultAssetId.value;
  if (scrollPhase.value === "capturing" && scrollTaskId.value) {
    assetId = await finishScrollPass();
  }
  if (!assetId) {
    // Fallback to copying current selection if user hasn't scrolled yet
    await confirmAndCopy();
    return;
  }
  busy.value = true;
  try {
    await sol.clipboard.writeImage(assetId, callOpts());
    await persistScrollHistory(assetId);
    await showToastAndExit("长截图已复制到剪贴板", context.value?.invocationId);
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function saveScrollImage() {
  if (busy.value) return;
  let assetId: string | null = scrollResultAssetId.value;
  if (scrollPhase.value === "capturing" && scrollTaskId.value) {
    assetId = await finishScrollPass();
  }
  if (!assetId) {
    await saveScreenshot();
    return;
  }
  busy.value = true;
  try {
    const stamp = new Date().toISOString().replace(/[-:]/g, "").replace("T", "-").slice(0, 15);
    const res = await sol.assets.export(
      assetId,
      { suggestedName: `Sol-long-screenshot-${stamp}.png`, format: "png" },
      callOpts(),
    );
    if (res.saved) {
      await persistScrollHistory(assetId);
      await showToastAndExit("长截图已保存", context.value?.invocationId);
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function cancelScrollMode() {
  await cancelActiveScrollTask();
  await exitPlugin();
}

async function copyOcrText(text: string) {
  if (!text) return;
  try {
    await sol.clipboard.writeText(text, callOpts());
    showInlineToast("文字已复制到剪贴板");
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  }
}

async function pinScreenshot() {
  if (continuous.value || pending.value.length) return;
  if (busy.value || !activeRect.value || !display.value) return;
  busy.value = true;
  selectedAnnotationId.value = null;
  try {
    const rendered = await renderSelectionPng();
    const rect = activeRect.value;
    pinnedDataUrl.value = rendered.dataUrl;
    pinnedBytes.value = rendered.bytes;
    await saveScreenshotHistory(
      rendered.dataUrl,
      rendered.width,
      rendered.height,
      rendered.bytes.byteLength,
      callOpts(),
    ).catch((cause) => {
      void sol.ui
        .toast({
          message: `截图历史保存失败：${cause instanceof Error ? cause.message : String(cause)}`,
          tone: "error",
        })
        .catch(() => {});
    });
    pinnedZoom.value = 1;
    pinnedOpacity.value = 1;
    const base = {
      x: Math.round(display.value.bounds.x + rect.left),
      y: Math.round(display.value.bounds.y + rect.top),
      width: Math.max(48, Math.round(rect.width)),
      height: Math.max(48, Math.round(rect.height)),
    };
    const image = new Image();
    image.src = rendered.dataUrl;
    await image.decode();
    pinnedBaseRect.value = base;
    await clearOverlaySurfaceForCapture();
    await sol.window.setBounds(base);
    closeOcr();
    releaseCapturedRegion();
    frozenFrame = null;
    phase.value = "pinned";
    suppressOverlay.value = false;
  } catch (cause) {
    suppressOverlay.value = false;
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function copyPinned() {
  if (!pinnedBytes.value || busy.value) return;
  busy.value = true;
  try {
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: pinnedBytes.value },
      callOpts(),
    );
    try {
      await sol.clipboard.writeImage(asset.assetId, callOpts());
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
    showInlineToast("贴图已复制到剪贴板");
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function savePinned() {
  if (!pinnedBytes.value || busy.value) return;
  busy.value = true;
  try {
    const asset = await sol.assets.createImage(
      { mimeType: "image/png", bytes: pinnedBytes.value },
      callOpts(),
    );
    let res;
    try {
      res = await sol.assets.export(
        asset.assetId,
        { suggestedName: "Sol-pinned.png", format: "png" },
        callOpts(),
      );
    } finally {
      void sol.assets.release(asset.assetId).catch(() => {});
    }
    if (res.saved) {
      showInlineToast("贴图已保存");
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function applyPinnedZoom(nextZoom: number) {
  if (!pinnedBaseRect.value) return;
  const clamped = Math.max(0.25, Math.min(4, Number(nextZoom.toFixed(2))));
  pinnedZoom.value = clamped;
  const state = await sol.window.getState(callOpts()).catch(() => null);
  const cx = state?.bounds ? state.bounds.x : pinnedBaseRect.value.x;
  const cy = state?.bounds ? state.bounds.y : pinnedBaseRect.value.y;
  await sol.window
    .setBounds({
      x: Math.round(cx),
      y: Math.round(cy),
      width: Math.max(48, Math.round(pinnedBaseRect.value.width * clamped)),
      height: Math.max(48, Math.round(pinnedBaseRect.value.height * clamped)),
    })
    .catch(() => {});
}

function onPinnedWheel(e: WheelEvent) {
  if (e.altKey) {
    const delta = e.deltaY < 0 ? 0.08 : -0.08;
    pinnedOpacity.value = Math.max(
      0.25,
      Math.min(1, Number((pinnedOpacity.value + delta).toFixed(2))),
    );
    return;
  }
  const factor = e.deltaY < 0 ? 1.1 : 0.9;
  void applyPinnedZoom(pinnedZoom.value * factor);
}

function handleEscape() {
  if (scrollPhase.value !== "idle") {
    void cancelScrollMode();
    return;
  }
  if (textEditor.value) {
    textEditor.value = null;
    return;
  }
  if (ocrPanelOpen.value) {
    ocrPanelOpen.value = false;
    return;
  }
  if (ocrActive.value) {
    closeOcr();
    return;
  }
  if (selectedAnnotationId.value) {
    selectedAnnotationId.value = null;
    return;
  }
  if (phase.value === "editing" && activeTool.value !== "select") {
    activeTool.value = "select";
    return;
  }
  void cancelSelection();
}

function onContextMenu(e: MouseEvent) {
  if (commandMode.value === "history") return;
  if (phase.value === "pinned") return;
  e.preventDefault();
  if (textEditor.value) {
    textEditorOpening = false;
    commitTextEditor();
    return;
  }
  if (ocrActive.value) {
    closeOcr();
    return;
  }
  if (selectedAnnotationId.value) {
    selectedAnnotationId.value = null;
    return;
  }
  if (phase.value === "editing") {
    if (scrollPhase.value !== "idle") {
      if (scrollPhase.value === "ready") {
        void cancelScrollMode();
      }
      return;
    }
    if (activeTool.value !== "select") {
      activeTool.value = "select";
    } else {
      resetAnnotations();
      activeRect.value = null;
      phase.value = "selecting";
    }
    return;
  }
  void cancelSelection();
}

function onKeyDown(e: KeyboardEvent) {
  if (commandMode.value === "history" || e.defaultPrevented || e.isComposing || e.keyCode === 229)
    return;
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    handleEscape();
    return;
  }

  if (textEditor.value) {
    return;
  }

  if (phase.value === "selecting") {
    if (e.key === " " || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a")) {
      e.preventDefault();
      activeRect.value = { left: 0, top: 0, width: viewportW.value, height: viewportH.value };
      phase.value = "editing";
    }
    return;
  }

  if (phase.value === "editing" && activeRect.value) {
    if (scrollPhase.value !== "idle") {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void saveScrollImage();
      } else if (e.key === "Enter") {
        e.preventDefault();
        void confirmScrollCopy();
      }
      return;
    }
    if ((e.key === "w" || e.key === "W") && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      enterScrollMode();
      return;
    }
    if ((e.key === "Delete" || e.key === "Backspace") && selectedAnnotationId.value) {
      e.preventDefault();
      deleteSelectedAnnotation();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
      e.preventDefault();
      redo();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveScreenshot();
      return;
    }
    if (e.key === "Enter" && !ocrActive.value) {
      e.preventDefault();
      void confirmAndCopy();
      return;
    }
    if (
      activeTool.value === "select" &&
      !ocrActive.value &&
      !selectedAnnotationId.value &&
      (e.key === "ArrowUp" ||
        e.key === "ArrowDown" ||
        e.key === "ArrowLeft" ||
        e.key === "ArrowRight")
    ) {
      e.preventDefault();
      if (capturedRegion.value) releaseCapturedRegion();
      const step = e.shiftKey ? 10 : 1;
      const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
      const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
      activeRect.value = clampDipRect(
        { ...activeRect.value, left: activeRect.value.left + dx, top: activeRect.value.top + dy },
        viewportW.value,
        viewportH.value,
      );
    }
  }
}

function onWindowResize() {
  viewportW.value = window.innerWidth;
  viewportH.value = window.innerHeight;
}

const unsubs = [
  sol.lifecycle.onEnter((next) => {
    context.value = next;
    if (next.commandCode === "history") {
      commandMode.value = "history";
      historyRefreshKey.value += 1;
      return;
    }
    commandMode.value = "capture";
    void initCapture();
  }),
  sol.lifecycle.onLeave((reason) => {
    // 启动器和快捷键会替换当前调用，截图资产仍属于同一个窗口会话。
    if (reason !== "replaced") {
      discardBatch();
    } else if (pending.value.length) {
      continuous.value = true;
    }
    captureSeq += 1;
    clearDisplaySession();
    exiting = false;
    busy.value = false;
    dragMode.value = "";
    dragOrigRect = null;
    dragOrigAnnotation = null;
    dragAnnotationHandle = null;
    void cancelActiveScrollTask();
    resetAnnotations();
    activeRect.value = null;
    hoveredSnap.value = null;
    drawBox.value = null;
    frozenFrame = null;
    suppressOverlay.value = true;
  }),
  sol.ui.onDefaultAction((event) => {
    if (event.action === "escape" && commandMode.value !== "history") {
      event.preventDefault();
      handleEscape();
    }
  }),
];

onMounted(() => {
  void sol.commands.ready().catch(() => {});
  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("contextmenu", onContextMenu);
  window.addEventListener("resize", onWindowResize);
});

onBeforeUnmount(() => {
  clearDisplaySession();
  discardBatch();
  void cancelActiveScrollTask();
  releaseScrollAsset();
  releaseCapturedRegion();
  window.removeEventListener("keydown", onKeyDown, true);
  window.removeEventListener("contextmenu", onContextMenu);
  window.removeEventListener("resize", onWindowResize);
  for (const off of unsubs) off();
});
</script>

<template>
  <!-- 0. 历史截屏模式 -->
  <HistoryPanel
    v-if="commandMode === 'history'"
    :call-opts="callOpts"
    :refresh-key="historyRefreshKey"
  />

  <div
    v-else-if="phase === 'paused' && !suppressOverlay"
    class="flex h-screen items-center justify-between rounded-xl border border-border bg-popover px-2 text-xs text-popover-foreground"
  >
    <span class="cursor-move px-2" @pointerdown="void sol.window.startDragging()">
      已截 {{ pending.length }} 张
    </span>
    <button
      class="rounded-lg bg-primary px-3 py-2 text-primary-foreground"
      :disabled="busy"
      @click="void initCapture()"
    >
      截下一张
    </button>
    <button
      class="rounded-lg px-2 py-2 hover:bg-accent"
      :disabled="busy"
      @click="void confirmAndCopy()"
    >
      {{ pending.length ? "结束并复制" : "结束" }}
    </button>
  </div>

  <!-- 1. 置顶贴图模式 -->
  <PinnedView
    v-else-if="phase === 'pinned' && pinnedDataUrl"
    :image-url="pinnedDataUrl"
    :zoom="pinnedZoom"
    :opacity="pinnedOpacity"
    @drag="void sol.window.startDragging().catch(() => {})"
    @wheel="onPinnedWheel"
    @copy="void copyPinned()"
    @save="void savePinned()"
    @reset-zoom="void applyPinnedZoom(1)"
    @close="void exitPlugin()"
  />

  <!-- 2. 全屏即时透明选区与标注模式 -->
  <div
    v-else-if="!suppressOverlay"
    class="fixed inset-0 overflow-hidden select-none"
    :class="
      phase === 'selecting' || activeTool !== 'select' ? 'cursor-crosshair' : 'cursor-default'
    "
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
  >
    <div
      v-if="scrollPhase === 'idle' && !displaySwitchingMask"
      :key="display?.id ?? 'none'"
      v-frozen-frame
      class="pointer-events-none fixed inset-0 [&>canvas]:size-full"
    />
    <div v-if="!shownRect" class="pointer-events-none fixed inset-0 bg-black/42" />

    <!-- 选区外四面半透明蒙版 -->
    <template v-if="shownRect">
      <div
        class="pointer-events-none fixed top-0 right-0 left-0 bg-black/42"
        :style="{ height: `${shownRect.top}px` }"
      />
      <div
        class="pointer-events-none fixed right-0 bottom-0 left-0 bg-black/42"
        :style="{ top: `${shownRect.top + shownRect.height}px` }"
      />
      <div
        class="pointer-events-none fixed left-0 bg-black/42"
        :style="{
          top: `${shownRect.top}px`,
          height: `${shownRect.height}px`,
          width: `${shownRect.left}px`,
        }"
      />
      <div
        class="pointer-events-none fixed right-0 bg-black/42"
        :style="{
          top: `${shownRect.top}px`,
          height: `${shownRect.height}px`,
          left: `${shownRect.left + shownRect.width}px`,
        }"
      />
    </template>

    <!-- 标注绘制层（长截图模式或按需抓帧期间隐藏） -->
    <canvas
      v-show="scrollPhase === 'idle'"
      ref="annotationCanvas"
      class="pointer-events-none fixed inset-0 z-10 h-full w-full"
    />

    <!-- 悬停标注时的细微虚线高亮 -->
    <div
      v-if="hoveredAnnotationBounds && phase === 'editing' && !ocrActive"
      class="pointer-events-none fixed z-15 rounded-[2px] border border-dashed border-primary/70"
      :style="{
        left: `${hoveredAnnotationBounds.left - 3}px`,
        top: `${hoveredAnnotationBounds.top - 3}px`,
        width: `${hoveredAnnotationBounds.width + 6}px`,
        height: `${hoveredAnnotationBounds.height + 6}px`,
      }"
    />

    <!-- 选中标注的编辑框与重塑手柄 -->
    <template v-if="selectedAnnotationBounds && phase === 'editing' && !ocrActive">
      <div
        class="pointer-events-none fixed z-16 rounded-[2px] border border-dashed border-primary shadow-[0_0_0_1px_var(--background)]"
        :style="{
          left: `${selectedAnnotationBounds.left - 3}px`,
          top: `${selectedAnnotationBounds.top - 3}px`,
          width: `${selectedAnnotationBounds.width + 6}px`,
          height: `${selectedAnnotationBounds.height + 6}px`,
        }"
      />
      <div
        v-for="h in selectedAnnotationHandles"
        :key="h.id"
        class="pointer-events-none fixed z-22 h-2.5 w-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-[1.5px] border-primary bg-background shadow-sm"
        :style="{ left: `${h.x}px`, top: `${h.y}px` }"
      />
    </template>

    <!-- 选区边框与 8 向手柄（黑白交替双色虚线，明暗/彩色背景皆清晰可见；长截图模式或非编辑态下禁用指针事件） -->
    <div
      v-if="shownRect"
      class="fixed z-20"
      :class="[
        phase !== 'editing' || (scrollPhase !== 'idle' && scrollPhase !== 'ready')
          ? 'pointer-events-none'
          : '',
      ]"
      :style="{
        left: `${shownRect.left}px`,
        top: `${shownRect.top}px`,
        width: `${shownRect.width}px`,
        height: `${shownRect.height}px`,
        cursor:
          phase === 'editing' && (scrollPhase === 'idle' || scrollPhase === 'ready')
            ? selectionBoxCursor
            : 'crosshair',
      }"
      @dblclick.stop="scrollPhase === 'idle' && onSelectionDoubleClick($event)"
    >
      <SelectionBorder :width="shownRect.width" :height="shownRect.height" />
      <template v-if="phase === 'editing' && (scrollPhase === 'idle' || scrollPhase === 'ready')">
        <div
          v-for="h in resizeHandles"
          :key="h.dir"
          :data-dir="h.dir"
          class="absolute h-2.5 w-2.5 rounded-full border-[1.5px] border-zinc-950 bg-white shadow-[0_0_0_1px_rgba(255,255,255,0.88),0_1px_3px_rgba(0,0,0,0.45)]"
          :class="h.cls"
        />
      </template>
    </div>

    <!-- 长截图提示浮窗 -->
    <div
      v-if="phase === 'editing' && activeRect && scrollPhase === 'ready'"
      class="pointer-events-none fixed z-25 rounded-lg bg-zinc-900/88 px-3.5 py-2 text-center text-xs text-white shadow-xl ring-1 ring-white/15 backdrop-blur-md"
      :style="selectionCenterStyle"
    >
      {{
        scrollMode === "manual"
          ? "点击开始滚动，随后在选区内手动滚轮翻页"
          : "点击开始滚动进行自动长截图"
      }}
    </div>
    <div
      v-else-if="phase === 'editing' && activeRect && scrollPhase === 'waiting'"
      class="pointer-events-none fixed z-25 max-w-64 space-y-1 rounded-lg bg-zinc-900/88 px-4 py-2.5 text-left text-xs leading-relaxed text-white shadow-xl ring-1 ring-white/15 backdrop-blur-md"
      :style="selectionCenterStyle"
    >
      <div>将鼠标移入选区域后将开始滚动截图</div>
      <div class="text-zinc-300">截图过程中请不要手动滚动</div>
    </div>
    <div
      v-else-if="
        phase === 'editing' && activeRect && scrollPhase === 'capturing' && scrollMode === 'manual'
      "
      class="pointer-events-none fixed top-4 left-1/2 z-25 -translate-x-1/2 rounded-full border border-border bg-popover/92 px-3.5 py-1 text-xs text-popover-foreground shadow-lg backdrop-blur-md"
    >
      已拼接 {{ scrollFrames }} 屏。请在选区内缓慢滚动，完成后点击「停止滚动」或 ✓
    </div>

    <!-- 长截图右侧实时拼接预览条 -->
    <ScrollPreviewStrip
      v-if="
        phase === 'editing' &&
        activeRect &&
        (scrollPhase === 'capturing' || (scrollPhase === 'paused' && scrollPreviewUrl))
      "
      :rect="activeRect"
      :viewport-w="viewportW"
      :viewport-h="viewportH"
      :preview-url="scrollPreviewUrl"
      :frames="scrollFrames"
      :phys-height="scrollHeight"
      :capturing="scrollPhase === 'capturing'"
      @bounds-change="onScrollPreviewBoundsChange"
    />

    <!-- 尺寸与吸附窗口标题提示（使用 Sol 主题变量） -->
    <div
      v-if="shownRect"
      class="pointer-events-none fixed z-20 flex items-center gap-1.5 rounded-md border border-border bg-popover/92 px-2 py-0.5 font-mono text-xs text-popover-foreground shadow-lg backdrop-blur-sm"
      :style="badgeStyle"
    >
      <span>{{ shownPhys.width }} × {{ shownPhys.height }}</span>
      <span
        v-if="phase === 'selecting' && hoveredSnap && !drawBox"
        class="max-w-44 truncate border-l border-border pl-1.5 font-sans text-xs text-muted-foreground"
      >
        {{ hoveredSnap.title }}
      </span>
    </div>

    <!-- 顶部操作提示（选取阶段） -->
    <div
      v-if="phase === 'selecting' && !drawBox"
      class="pointer-events-none fixed top-4 left-1/2 z-20 -translate-x-1/2 rounded-full border border-border bg-popover/90 px-3.5 py-1 text-xs text-popover-foreground shadow-lg backdrop-blur-md"
    >
      <span v-if="continuous" class="mr-3">已截 {{ pending.length }} 张</span>
      <span class="mr-3">拖拽框选</span>
      <span class="mr-3">单击吸附窗口</span>
      <span class="mr-3">空格全屏</span>
      {{ continuous ? "Esc 取消本次截图" : "Esc 退出" }}
    </div>

    <!-- 行内文字标注输入框：contenteditable div 与基线探针共享完全相同的行盒模型，实现零偏移提交 -->
    <div
      v-if="textEditor"
      ref="textInputRef"
      contenteditable="plaintext-only"
      class="fixed z-35 m-0 box-border min-w-12 rounded-[2px] bg-transparent p-0 whitespace-pre outline-none select-text"
      :style="{
        left: `${textEditor.x - 1}px`,
        top: `${textEditor.y - 1}px`,
        minHeight: `${textLineHeight(fontSize)}px`,
        color: activeColor,
        border: `1px dashed ${activeColor}`,
        fontSize: `${fontSize}px`,
        fontWeight: fontWeight,
        lineHeight: `${textLineHeight(fontSize)}px`,
        fontFamily: TEXT_FONT_FAMILY,
      }"
      @pointerdown.stop
      @mousedown.stop
      @keydown="onTextEditorKeyDown"
      @blur="commitTextEditor"
    />

    <!-- 选区内像素对齐自定义划选与 Ctrl 多选文字层 -->
    <OcrTextLayer
      v-if="phase === 'editing' && activeRect && ocrActive"
      :rect="activeRect"
      :blocks="ocrBlocks"
      :scale-x="ocrScaleX"
      :scale-y="ocrScaleY"
      :offset-x="ocrOffsetX"
      :offset-y="ocrOffsetY"
      :loading="ocrLoading"
      :error="ocrError"
      @copy="void copyOcrText($event)"
      @copy-all="void copyOcrText(ocrText)"
      @open-panel="ocrPanelOpen = true"
      @close="closeOcr"
    />

    <!-- 常规选区操作栏 -->
    <ActionToolbar
      v-if="phase === 'editing' && activeRect && scrollPhase === 'idle'"
      :tool="activeTool"
      :pending="pending.length"
      :continuous="continuous"
      @toggle-continuous="continuous = !continuous"
      :selected-kind="selectedAnnotation?.kind ?? null"
      :color="activeColor"
      :stroke-width="strokeWidth"
      :font-size="fontSize"
      :font-weight="fontWeight"
      :shape-filled="shapeFilled"
      :mosaic-style="mosaicStyle"
      :mosaic-brush-size="mosaicBrushSize"
      :next-step-number="nextStepNumber"
      :can-undo="undoHistory.length > 0"
      :can-redo="redoHistory.length > 0"
      :busy="busy"
      :ocr-busy="ocrLoading"
      :ocr-active="ocrActive"
      :style-pos="toolbarStyle"
      :sub-bar-above="toolbarLayout.subBarAbove"
      @update:tool="activeTool = $event"
      @update:color="onUpdateColor"
      @update:stroke-width="onUpdateStrokeWidth"
      @update:font-size="onUpdateFontSize"
      @update:font-weight="onUpdateFontWeight"
      @update:shape-filled="onUpdateShapeFilled"
      @update:mosaic-style="mosaicStyle = $event"
      @update:mosaic-brush-size="mosaicBrushSize = $event"
      @reset-step="nextStepNumber = 1"
      @undo="undo"
      @redo="redo"
      @ocr="void toggleOcr()"
      @scroll="enterScrollMode"
      @pin="void pinScreenshot()"
      @save="void saveScreenshot()"
      @cancel="void cancelSelection()"
      @confirm="void confirmAndCopy()"
    />

    <!-- 长截图专属操作栏（手动/自动切换 · 开始滚动 / 停止滚动 / 继续滚动 / 保存 / 取消 / 确认） -->
    <ScrollToolbar
      v-else-if="phase === 'editing' && activeRect && scrollPhase !== 'idle'"
      :scroll-phase="scrollPhase"
      :scroll-mode="scrollMode"
      :busy="busy"
      :can-output="Boolean(scrollResultAssetId) || scrollPhase === 'capturing'"
      :style-pos="scrollToolbarStyle"
      @update:scroll-mode="scrollMode = $event"
      @start="beginScrollWaiting"
      @stop="void stopScroll()"
      @resume="beginScrollWaiting"
      @save="void saveScrollImage()"
      @cancel="void cancelScrollMode()"
      @confirm="void confirmScrollCopy()"
    />

    <!-- 可选：完整 OCR 文本编辑浮窗 -->
    <OcrPanel
      v-if="ocrPanelOpen"
      :text="ocrText"
      :loading="ocrLoading"
      :error="ocrError"
      @copy="void copyOcrText($event)"
      @close="ocrPanelOpen = false"
    />

    <!-- 错误提示条 -->
    <div
      v-if="error"
      class="fixed top-4 right-4 z-50 flex max-w-md items-center gap-2 rounded-lg bg-destructive px-3 py-2 text-xs text-white shadow-xl"
      @pointerdown.stop
    >
      <span class="flex-1">{{ error }}</span>
      <button type="button" class="underline" @click="error = ''">关闭</button>
    </div>
  </div>
</template>
