<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import {
  freezeDisplay,
  sol,
  SolError,
  type AssetUrl,
  type AudioDevice,
  type CallOptions,
  type CaptureSource,
  type DisplayInfo,
  type InvocationContext,
  type RecordingSnapshot,
  type WindowResizeDirection,
} from "@sol/sdk";
import { PhPause as Pause, PhPlay as Play } from "@phosphor-icons/vue";
import { SelectionBorder } from "@sol/ui";
import {
  controlBounds,
  toolbarPosition,
  clampHud,
  findDisplayAtPoint,
  interpolateSnapRect,
  isSameSnapRect,
  matchDisplaySource,
  HUD_W,
  HUD_H,
} from "./controls";
import HistoryPanel from "./components/HistoryPanel.vue";
import SelectionToolbar from "./components/SelectionToolbar.vue";
import PreviewPanel from "./components/PreviewPanel.vue";

interface DipRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

interface SnapWindow extends DipRect {
  title: string;
}

type Phase = "selecting" | "locked" | "countdown" | "recording" | "preview";

const commandMode = ref<"record" | "history">("record");
const historyRefreshKey = ref(0);
const context = shallowRef<InvocationContext | null>(null);
const phase = ref<Phase>("selecting");
const suppressOverlay = ref(true);
let selectionSeq = 0;
let frozenFrame: HTMLCanvasElement | null = null;
const vFrozenFrame = {
  mounted(el: HTMLElement) {
    if (frozenFrame) el.replaceChildren(frozenFrame);
  },
};
const error = ref("");
const busy = ref(false);

// Display & sources
const display = ref<DisplayInfo | null>(null);
const displaySource = ref<CaptureSource | null>(null);
const viewportW = ref(window.innerWidth);
const viewportH = ref(window.innerHeight);
const snapWindows = ref<SnapWindow[]>([]);
const micDevices = ref<AudioDevice[]>([]);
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

// Selection state (in CSS/DIP px relative to display)
const SNAP_DEBOUNCE_MS = 45;
const SNAP_TRANSITION_MS = 140;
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
  if (!startRect || isSameSnapRect(startRect, targetRect)) {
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
    animatedSnapRect.value = interpolateSnapRect(startRect, targetRect, progress);
    snapAnimFrame = requestAnimationFrame(step);
  };
  snapAnimFrame = requestAnimationFrame(step);
}

function transitionHoveredSnap(next: SnapWindow | null) {
  if (isSameSnapRect(hoveredSnap.value, next) && hoveredSnap.value?.title === next?.title) {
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
  if (isSameSnapRect(hoveredSnap.value, next) && hoveredSnap.value?.title === next?.title) {
    clearSnapDebounce();
    return;
  }
  if (
    snapDebounceTimer &&
    isSameSnapRect(pendingSnap, next) &&
    pendingSnap?.title === next?.title
  ) {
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
const activeRect = ref<DipRect | null>(null);
const dragMode = ref<"" | "draw" | "move" | "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w">("");
let dragStartX = 0;
let dragStartY = 0;
let dragOrigRect: DipRect | null = null;
let recordedPhysSize: { width: number; height: number } | null = null;
const drawBox = ref<DipRect | null>(null);

// Record config
const ratio = ref("custom");
const fps = ref<24 | 30 | 60>(30);
const format = ref<"mp4" | "gif">("mp4");
const systemAudio = ref(false);
const microphone = ref(false);
const microphoneDeviceId = ref<string | null>(null);
const includeCursor = ref(true);

// Countdown
const countdownNum = ref(3);
let cdTimer: ReturnType<typeof setInterval> | null = null;

// Recording & Preview
const snapshot = ref<RecordingSnapshot | null>(null);
const previewAssetId = ref("");
const previewUrl = ref("");
const canTrim = ref(false);
const previewFormat = ref<"mp4" | "gif">("mp4");
const previewBytes = ref(0);
let activeAssetUrl: AssetUrl | null = null;
let pollTimer: ReturnType<typeof setInterval> | null = null;

const callOpts = (): CallOptions => ({
  invocationId: context.value?.invocationId,
  signal: context.value?.signal,
});

const scale = computed(() => display.value?.scaleFactor || window.devicePixelRatio || 1);

const shownRect = computed<DipRect | null>(() => {
  if (displaySwitchingMask.value) return null;
  if (phase.value === "locked" || phase.value === "countdown" || phase.value === "recording") {
    return activeRect.value;
  }
  if (dragMode.value === "draw" && drawBox.value) return drawBox.value;
  if (phase.value === "selecting") return animatedSnapRect.value ?? hoveredSnap.value;
  return null;
});

function toPhysRect(r: DipRect) {
  const s = scale.value;
  const maxW =
    displaySource.value?.bounds.width ||
    Math.round((display.value?.bounds.width || viewportW.value) * s);
  const maxH =
    displaySource.value?.bounds.height ||
    Math.round((display.value?.bounds.height || viewportH.value) * s);
  const x = Math.max(0, Math.min(maxW - 2, Math.round(r.left * s)));
  const y = Math.max(0, Math.min(maxH - 2, Math.round(r.top * s)));
  const w = Math.max(2, Math.min(maxW - x, Math.floor((r.width * s) / 2) * 2));
  const h = Math.max(2, Math.min(maxH - y, Math.floor((r.height * s) / 2) * 2));
  return { x, y, width: w, height: h };
}

function physToDipRect(px: number, py: number, pw: number, ph: number): DipRect {
  const s = scale.value;
  return { left: px / s, top: py / s, width: pw / s, height: ph / s };
}

const shownPhys = computed(() => {
  const target =
    phase.value === "selecting" && !drawBox.value ? hoveredSnap.value : shownRect.value;
  if (!target) return { width: 0, height: 0 };
  return toPhysRect(target);
});

const borderOutset = computed(() => {
  if (!shownRect.value || phase.value !== "recording") {
    return { left: 0, top: 0, right: 0, bottom: 0 };
  }
  // 录制中边框整体外扩 4 DIP（1px 线宽位于 [-4, -3] DIP），在录制区域外留出 3 DIP 安全缓冲，
  // 贴近屏幕边缘的边由外层 overflow-hidden 自然裁切，绝不向内缩进录制画面。
  return { left: 4, top: 4, right: 4, bottom: 4 };
});

const maskCutout = computed<DipRect | null>(() => {
  const r = shownRect.value;
  if (!r) return null;
  if (phase.value !== "recording") return r;
  // 录制中蒙版外扩 1 DIP，避免小数缩放倍率下抗锯齿渗入录制区域最外圈像素。
  const pad = 1;
  const left = Math.max(0, r.left - pad);
  const top = Math.max(0, r.top - pad);
  const right = r.left + r.width + pad;
  const bottom = r.top + r.height + pad;
  return {
    left,
    top,
    width: Math.max(0, right - left),
    height: Math.max(0, bottom - top),
  };
});

const badgeStyle = computed(() => {
  const r = shownRect.value;
  if (!r) return {};
  const top = r.top >= 28 ? r.top - 26 : r.top + 6;
  const left = Math.max(6, Math.min(viewportW.value - 110, r.left));
  return { left: `${left}px`, top: `${top}px` };
});

const controlArea = computed(() => {
  const bounds = { x: 0, y: 0, width: viewportW.value, height: viewportH.value };
  return controlBounds(display.value ?? { bounds, workArea: bounds });
});

const toolbarStyle = computed(() => {
  const r = activeRect.value;
  if (!r) return { transform: "none", top: "12px" };
  const area = controlArea.value;
  const { top, right } = toolbarPosition(area, r);
  return {
    transform: `translateX(max(${area.left - 12}px, ${right - 12}px - 100%))`,
    top: `${top}px`,
  };
});

const toolbarOpenUpward = computed(() => {
  const top = Number.parseFloat(toolbarStyle.value.top);
  return top > controlArea.value.bottom - 210;
});

const countdownStyle = computed(() => {
  const r = activeRect.value;
  if (!r) return {};
  const cx = Math.max(56, Math.min(viewportW.value - 56, r.left + r.width / 2));
  const cy = Math.max(56, Math.min(viewportH.value - 56, r.top + r.height / 2));
  return { left: `${cx}px`, top: `${cy}px`, transform: "translate(-50%, -50%)" };
});

function clampDipRect(r: DipRect): DipRect {
  const vw = viewportW.value;
  const vh = viewportH.value;
  const w = Math.max(24, Math.min(vw, r.width));
  const h = Math.max(24, Math.min(vh, r.height));
  const left = Math.max(0, Math.min(vw - w, r.left));
  const top = Math.max(0, Math.min(vh - h, r.top));
  return { left, top, width: w, height: h };
}

function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const m = String(Math.floor(totalSec / 60)).padStart(2, "0");
  const s = String(totalSec % 60).padStart(2, "0");
  return `${m}:${s}`;
}

function releasePreview() {
  activeAssetUrl?.release();
  activeAssetUrl = null;
  previewUrl.value = "";
  previewAssetId.value = "";
  previewBytes.value = 0;
}

async function discardPendingTask() {
  try {
    const cur = await sol.screen.record.getCurrent(callOpts());
    if (cur && cur.state === "completed") {
      await sol.screen.record.cancel(cur.taskId, callOpts()).catch(() => {});
    }
  } catch {
    // ignore
  }
}

async function discardAndExit() {
  await discardPendingTask();
  await exitPlugin();
}

async function restoreSelectionWindow() {
  if (phase.value === "preview") {
    await Promise.all([
      sol.window.setResizable(false).catch(() => {}),
      sol.window.setSkipTaskbar(true).catch(() => {}),
    ]);
  } else if (phase.value === "recording") {
    await sol.window.setIgnoreCursorEvents(false).catch(() => {});
  }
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
  selectionSeq++;
  clearDisplaySession();
  frozenFrame = null;
  stopCountdown();
  stopPolling();
  releasePreview();
  activeRect.value = null;
  hoveredSnap.value = null;
  drawBox.value = null;
  suppressOverlay.value = true;
  await restoreSelectionWindow();
  phase.value = "selecting";
  await sol.window.hide().catch(async () => {
    await sol.window.close().catch(() => {});
  });
}

function buildSnapList(disp: DisplayInfo, source: CaptureSource): SnapWindow[] {
  const s = disp.scaleFactor || 1;
  const dispPhysX = source.bounds.x;
  const dispPhysY = source.bounds.y;
  const dispPhysW = source.bounds.width;
  const dispPhysH = source.bounds.height;
  const wins: SnapWindow[] = [];
  for (const item of allSources) {
    if (item.kind !== "window") continue;
    if (item.name === "屏幕录制" || item.name === "Screen Recorder") continue;
    if (item.contentBounds) {
      const cx1 = Math.max(dispPhysX, item.contentBounds.x);
      const cy1 = Math.max(dispPhysY, item.contentBounds.y);
      const cx2 = Math.min(dispPhysX + dispPhysW, item.contentBounds.x + item.contentBounds.width);
      const cy2 = Math.min(dispPhysY + dispPhysH, item.contentBounds.y + item.contentBounds.height);
      const cpw = cx2 - cx1;
      const cph = cy2 - cy1;
      if (cpw >= 32 && cph >= 32) {
        wins.push({
          left: (cx1 - dispPhysX) / s,
          top: (cy1 - dispPhysY) / s,
          width: cpw / s,
          height: cph / s,
          title: item.name,
        });
      }
    }
    const rx1 = Math.max(dispPhysX, item.bounds.x);
    const ry1 = Math.max(dispPhysY, item.bounds.y);
    const rx2 = Math.min(dispPhysX + dispPhysW, item.bounds.x + item.bounds.width);
    const ry2 = Math.min(dispPhysY + dispPhysH, item.bounds.y + item.bounds.height);
    const pw = rx2 - rx1;
    const ph = ry2 - ry1;
    if (pw < 32 || ph < 32) continue;
    wins.push({
      left: (rx1 - dispPhysX) / s,
      top: (ry1 - dispPhysY) / s,
      width: pw / s,
      height: ph / s,
      title: item.name,
    });
  }
  const dispW = dispPhysW / s;
  const dispH = dispPhysH / s;
  const hasFullDisplay = wins.some(
    (item) =>
      Math.abs(item.left) <= 1 &&
      Math.abs(item.top) <= 1 &&
      Math.abs(item.width - dispW) <= 1 &&
      Math.abs(item.height - dispH) <= 1,
  );
  if (!hasFullDisplay && dispW >= 32 && dispH >= 32) {
    wins.push({
      left: 0,
      top: 0,
      width: dispW,
      height: dispH,
      title: "桌面",
    });
  }
  return wins;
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
    if (seq !== selectionSeq || phase.value !== "selecting") return;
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
  cursor: { x: number; y: number } | null,
  seq: number,
  initial = false,
) {
  const source = displaySourceMap.get(disp.id);
  if (!source) throw new Error("未找到可捕获的显示器");
  const wins = buildSnapList(disp, source);
  const canvas = await ensureDisplayFrame(disp.id, source);
  if (seq !== selectionSeq || (!initial && (phase.value !== "selecting" || dragMode.value))) return;

  if (!initial) {
    displaySwitchingMask.value = true;
    setHoveredSnapImmediate(null);
    await nextTick();
    await waitPaintFrame();
    if (seq !== selectionSeq || phase.value !== "selecting" || dragMode.value) {
      displaySwitchingMask.value = false;
      return;
    }
  }

  try {
    await sol.window.setAlwaysOnTop(true).catch(() => {});
    await sol.window.setBounds(disp.bounds).catch(() => {});
    if (seq !== selectionSeq || (!initial && (phase.value !== "selecting" || dragMode.value)))
      return;

    display.value = disp;
    displaySource.value = source;
    frozenFrame = canvas;
    viewportW.value = disp.bounds.width || window.innerWidth;
    viewportH.value = disp.bounds.height || window.innerHeight;
    snapWindows.value = wins;
    if (cursor && phase.value === "selecting" && !dragMode.value) {
      const localX = Math.max(0, Math.min(viewportW.value, cursor.x - disp.bounds.x));
      const localY = Math.max(0, Math.min(viewportH.value, cursor.y - disp.bounds.y));
      const target = findSnapAt(localX, localY);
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
    if (seq !== selectionSeq || phase.value !== "selecting") {
      stopDisplayWatcher();
      return;
    }
    if (dragMode.value || displaySwitching || suppressOverlay.value) return;
    displaySwitching = true;
    try {
      const cursor = await sol.screen.getCursorPoint(callOpts()).catch(() => null);
      if (seq !== selectionSeq || phase.value !== "selecting" || dragMode.value || !cursor) return;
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
      startDisplayWatcher(selectionSeq);
    }
  } else {
    stopDisplayWatcher();
    clearSnapDebounce();
    stopSnapAnimation();
  }
});

async function initOverlaySelection() {
  const seq = ++selectionSeq;
  clearDisplaySession();
  const wasVisible = !suppressOverlay.value;
  frozenFrame = null;
  error.value = "";
  releasePreview();
  // 保持覆盖层透明直到吸附窗口与显示器边界就绪，一次性渲染到位，避免先全屏变暗再切出吸附框的闪屏
  suppressOverlay.value = true;
  await Promise.all([restoreSelectionWindow(), wasVisible && waitPaintFrames()]);
  if (seq !== selectionSeq) return;
  phase.value = "selecting";
  activeRect.value = null;
  hoveredSnap.value = null;
  drawBox.value = null;

  try {
    // Load audio devices asynchronously so WASAPI COM enumeration never delays overlay display
    void sol.screen.record
      .devices(callOpts())
      .then((audioList) => {
        micDevices.value = audioList.filter((d) => d.kind === "microphone");
      })
      .catch(() => {});

    const [cursor, displays, srcList] = await Promise.all([
      sol.screen.getCursorPoint(callOpts()).catch(() => null),
      sol.screen.getDisplays(callOpts()).catch(() => [] as DisplayInfo[]),
      sol.screen.sources(callOpts()),
    ]);
    if (seq !== selectionSeq) return;
    const resolvedDisplays = displays.length
      ? displays
      : [await sol.screen.getPrimaryDisplay(callOpts())];
    if (seq !== selectionSeq) return;
    const physBoundsList = await Promise.all(
      resolvedDisplays.map((d) =>
        sol.screen.dipToScreenRect(d.bounds, callOpts()).catch(() => null),
      ),
    );
    if (seq !== selectionSeq) return;

    allDisplays = resolvedDisplays;
    allSources = srcList;
    displaySourceMap = new Map();
    resolvedDisplays.forEach((d, index) => {
      const matched = matchDisplaySource(d, srcList, physBoundsList[index]);
      if (matched) displaySourceMap.set(d.id, matched);
    });

    const disp = findDisplayAtPoint(resolvedDisplays, cursor);
    if (!disp) throw new Error("未找到可捕获的显示器");

    if (resolvedDisplays.length > 1) {
      void prewarmOtherDisplays(disp.id, seq);
    }
    await activateDisplay(disp, cursor, seq, true);
    if (seq !== selectionSeq) return;
    if (resolvedDisplays.length > 1) {
      startDisplayWatcher(seq);
    }
  } catch (cause) {
    if (seq !== selectionSeq) return;
    const message = cause instanceof Error ? cause.message : String(cause);
    await sol.ui.toast({ message, tone: "error" }).catch(() => {});
    if (seq === selectionSeq) await exitPlugin();
  }
}

function findSnapAt(x: number, y: number): SnapWindow | null {
  for (const w of snapWindows.value) {
    if (x >= w.left && x <= w.left + w.width && y >= w.top && y <= w.top + w.height) {
      return w;
    }
  }
  return null;
}

function isPausedRecording(): boolean {
  return phase.value === "recording" && snapshot.value?.state === "paused";
}

function onOverlayPointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
  if (
    phase.value === "countdown" ||
    phase.value === "preview" ||
    (phase.value === "recording" && !isPausedRecording())
  ) {
    return;
  }
  dragStartX = e.clientX;
  dragStartY = e.clientY;

  if (isPausedRecording() && activeRect.value) {
    const target = e.target as HTMLElement | null;
    if (target?.dataset?.selbox === "1") {
      dragMode.value = "move";
      dragOrigRect = { ...activeRect.value };
      target.setPointerCapture?.(e.pointerId);
    }
    return;
  }

  if (phase.value === "locked" && activeRect.value) {
    const target = e.target as HTMLElement | null;
    const dir = target?.dataset?.dir as typeof dragMode.value | undefined;
    if (dir) {
      dragMode.value = dir;
      dragOrigRect = { ...activeRect.value };
      return;
    }
    if (target?.dataset?.selbox === "1") {
      dragMode.value = "move";
      dragOrigRect = { ...activeRect.value };
      return;
    }
    return;
  }

  clearSnapDebounce();
  stopSnapAnimation();
  dragMode.value = "draw";
  drawBox.value = null;
}

function onOverlayPointerMove(e: PointerEvent) {
  if (phase.value === "selecting" && !dragMode.value) {
    scheduleHoveredSnap(findSnapAt(e.clientX, e.clientY));
    return;
  }
  if (dragMode.value === "draw") {
    if (drawBox.value || Math.hypot(e.clientX - dragStartX, e.clientY - dragStartY) >= 5) {
      drawBox.value = {
        left: Math.min(dragStartX, e.clientX),
        top: Math.min(dragStartY, e.clientY),
        width: Math.abs(e.clientX - dragStartX),
        height: Math.abs(e.clientY - dragStartY),
      };
    }
    return;
  }
  if ((phase.value === "locked" || isPausedRecording()) && dragMode.value && dragOrigRect) {
    const dx = e.clientX - dragStartX;
    const dy = e.clientY - dragStartY;
    const minDip = 24;
    let next = { ...dragOrigRect };
    if (dragMode.value === "move") {
      next.left += dx;
      next.top += dy;
    } else {
      if (dragMode.value.includes("e")) next.width = Math.max(minDip, dragOrigRect.width + dx);
      if (dragMode.value.includes("s")) next.height = Math.max(minDip, dragOrigRect.height + dy);
      if (dragMode.value.includes("w")) {
        const right = dragOrigRect.left + dragOrigRect.width;
        const left = Math.min(right - minDip, Math.max(0, dragOrigRect.left + dx));
        next.left = left;
        next.width = right - left;
      }
      if (dragMode.value.includes("n")) {
        const bottom = dragOrigRect.top + dragOrigRect.height;
        const top = Math.min(bottom - minDip, Math.max(0, dragOrigRect.top + dy));
        next.top = top;
        next.height = bottom - top;
      }
    }
    activeRect.value = clampDipRect(next);
  }
}

function onOverlayPointerUp(e: PointerEvent) {
  if (e.button !== 0) return;
  if (isPausedRecording()) {
    const moved = dragMode.value === "move";
    dragMode.value = "";
    dragOrigRect = null;
    if (moved) {
      void syncHudInteractiveRect();
      void applyPausedSelection();
    }
    return;
  }
  if (phase.value === "locked") {
    dragMode.value = "";
    dragOrigRect = null;
    return;
  }
  if (dragMode.value !== "draw") return;
  dragMode.value = "";

  const dist = Math.hypot(e.clientX - dragStartX, e.clientY - dragStartY);
  const snapTarget =
    !drawBox.value && dist < 5 ? (findSnapAt(e.clientX, e.clientY) ?? hoveredSnap.value) : null;
  if (snapTarget) {
    activeRect.value = clampDipRect(snapTarget);
    phase.value = "locked";
    drawBox.value = null;
    return;
  }
  if (drawBox.value && drawBox.value.width >= 16 && drawBox.value.height >= 16) {
    activeRect.value = clampDipRect(drawBox.value);
    phase.value = "locked";
  }
  drawBox.value = null;
}

function onUpdateSize(w: number, h: number) {
  if (!activeRect.value) return;
  const s = scale.value;
  activeRect.value = clampDipRect({
    ...activeRect.value,
    width: Math.max(32, Math.floor(w / 2) * 2) / s,
    height: Math.max(32, Math.floor(h / 2) * 2) / s,
  });
}

function onUpdateRatio(val: string) {
  ratio.value = val;
  if (val === "custom" || !activeRect.value) return;
  const [rw, rh] = val.split(":").map(Number);
  const phys = toPhysRect(activeRect.value);
  let nw = phys.width;
  let nh = Math.round((nw * rh) / rw);
  const maxPhysH = Math.round((window.innerHeight - activeRect.value.top) * scale.value);
  if (nh > maxPhysH) {
    nh = maxPhysH;
    nw = Math.round((nh * rw) / rh);
  }
  activeRect.value = clampDipRect({
    ...activeRect.value,
    width: Math.max(32, Math.floor(nw / 2) * 2) / scale.value,
    height: Math.max(32, Math.floor(nh / 2) * 2) / scale.value,
  });
}

function onUpdateFormat(val: "mp4" | "gif") {
  format.value = val;
  if (val === "gif") {
    systemAudio.value = false;
    microphone.value = false;
  }
}

function stopCountdown() {
  if (cdTimer) {
    clearInterval(cdTimer);
    cdTimer = null;
  }
}

function startCountdown() {
  if (!activeRect.value) return;
  stopCountdown();
  countdownNum.value = 3;
  phase.value = "countdown";
  cdTimer = setInterval(() => {
    countdownNum.value -= 1;
    if (countdownNum.value <= 0) {
      void beginRecording();
    }
  }, 1000);
}

function cancelCountdown() {
  stopCountdown();
  phase.value = "locked";
}

const hudPos = ref<{ x: number; y: number }>({ x: 24, y: 24 });
let hudDrag: { startX: number; startY: number; origX: number; origY: number } | null = null;

function syncHudInteractiveRect() {
  const rects = [{ x: hudPos.value.x, y: hudPos.value.y, width: HUD_W, height: HUD_H }];
  if (snapshot.value?.state === "paused" && activeRect.value) {
    const r = activeRect.value;
    rects.push({
      x: Math.max(0, Math.round(r.left - 4)),
      y: Math.max(0, Math.round(r.top - 4)),
      width: Math.round(r.width + 8),
      height: Math.round(r.height + 8),
    });
  }
  return sol.window
    .setIgnoreCursorEvents(true, {
      interactiveRects: rects,
    })
    .catch(() => {});
}

function positionRecordingHud(sel: DipRect) {
  const area = controlArea.value;
  const below = sel.top + sel.height + 12;
  const above = sel.top - HUD_H - 12;
  const y = below + HUD_H <= area.bottom || above < area.top ? below : above;
  hudPos.value = clampHud(area, sel.left, y);
}

function onHudPointerDown(e: PointerEvent) {
  hudDrag = {
    startX: e.clientX,
    startY: e.clientY,
    origX: hudPos.value.x,
    origY: hudPos.value.y,
  };
  (e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
}

function onHudPointerMove(e: PointerEvent) {
  if (!hudDrag) return;
  hudPos.value = clampHud(
    controlArea.value,
    hudDrag.origX + e.clientX - hudDrag.startX,
    hudDrag.origY + e.clientY - hudDrag.startY,
  );
}

function onHudPointerUp() {
  if (!hudDrag) return;
  hudDrag = null;
  void syncHudInteractiveRect();
}

async function positionPreviewWindow() {
  const disp = display.value ?? (await sol.screen.getPrimaryDisplay(callOpts()));
  display.value = disp;
  const w = Math.min(780, Math.max(480, disp.workArea.width - 48));
  const h = Math.min(560, Math.max(380, disp.workArea.height - 48));
  const x = disp.workArea.x + Math.round((disp.workArea.width - w) / 2);
  const y = disp.workArea.y + Math.round((disp.workArea.height - h) / 2);
  await sol.window.setAlwaysOnTop(false).catch(() => {});
  await sol.window.setBounds({ x, y, width: w, height: h });
}

async function applyPausedSelection() {
  if (
    !activeRect.value ||
    !displaySource.value ||
    !snapshot.value ||
    snapshot.value.state !== "paused"
  ) {
    return;
  }
  const phys = toPhysRect(activeRect.value);
  const dispPhysX = displaySource.value.bounds.x;
  const dispPhysY = displaySource.value.bounds.y;
  const width = recordedPhysSize?.width ?? phys.width;
  const height = recordedPhysSize?.height ?? phys.height;
  const maxX = Math.max(0, displaySource.value.bounds.width - width);
  const maxY = Math.max(0, displaySource.value.bounds.height - height);
  const x = dispPhysX + Math.min(Math.round(maxX), Math.max(0, phys.x));
  const y = dispPhysY + Math.min(Math.round(maxY), Math.max(0, phys.y));

  try {
    const selection = await sol.screen.createSelection(
      {
        sourceId: displaySource.value.id,
        mode: "region",
        rect: { x, y, width, height },
      },
      callOpts(),
    );
    await sol.screen.record.setSelection(snapshot.value.taskId, selection, callOpts());
    activeRect.value = physToDipRect(x - dispPhysX, y - dispPhysY, width, height);
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  }
}

function waitPaintFrames(count = 2): Promise<void> {
  return new Promise((resolve) => {
    let remaining = Math.max(1, count);
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      resolve();
    };
    const timer = setTimeout(finish, 80);
    const step = () => {
      remaining -= 1;
      if (remaining <= 0) {
        clearTimeout(timer);
        finish();
        return;
      }
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  });
}

async function beginRecording() {
  stopCountdown();
  if (!activeRect.value || !displaySource.value || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const selDip = activeRect.value;
    const phys = toPhysRect(selDip);
    recordedPhysSize = { width: phys.width, height: phys.height };
    const dispPhysX = displaySource.value.bounds.x;
    const dispPhysY = displaySource.value.bounds.y;
    // 先把选区对齐到精确物理边界并切到录制渲染态（隐藏倒计时/徽章、外扩虚线框），
    // 等待两帧合成提交后再开始采集，防止首帧录进倒计时或选区线。
    const alignedDip = physToDipRect(phys.x, phys.y, phys.width, phys.height);
    activeRect.value = alignedDip;
    snapshot.value = null;
    phase.value = "recording";
    positionRecordingHud(alignedDip);
    await nextTick();
    await waitPaintFrames(2);

    const selection = await sol.screen.createSelection(
      {
        sourceId: displaySource.value.id,
        mode: "region",
        rect: {
          x: dispPhysX + phys.x,
          y: dispPhysY + phys.y,
          width: phys.width,
          height: phys.height,
        },
      },
      callOpts(),
    );

    const next = await sol.screen.record.start(
      {
        selection,
        format: format.value,
        fps: fps.value,
        systemAudio: { enabled: format.value === "mp4" && systemAudio.value },
        microphone: {
          enabled: format.value === "mp4" && microphone.value,
          ...(microphone.value && microphoneDeviceId.value
            ? { deviceId: microphoneDeviceId.value }
            : {}),
        },
        includeCursor: includeCursor.value,
      },
      callOpts(),
    );
    frozenFrame = null;
    snapshot.value = next;
    await syncHudInteractiveRect();
    startPolling();
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
    await sol.window.setIgnoreCursorEvents(false).catch(() => {});
    if (display.value) {
      await sol.window.setAlwaysOnTop(true).catch(() => {});
      await sol.window.setBounds(display.value.bounds).catch(() => {});
    }
    phase.value = "locked";
  } finally {
    busy.value = false;
  }
}

async function loadPreview(assetId: string, fmt: "mp4" | "gif", byteSize = 0) {
  await sol.window.setIgnoreCursorEvents(false).catch(() => {});
  await sol.window.hide().catch(() => {});
  releasePreview();
  previewAssetId.value = assetId;
  previewFormat.value = fmt;
  previewBytes.value = byteSize;
  activeAssetUrl = await sol.assets.getUrl(assetId, callOpts());
  previewUrl.value = activeAssetUrl.url;
  await sol.window.setResizable(true).catch(() => {});
  await sol.window.setSkipTaskbar(false).catch(() => {});
  await positionPreviewWindow().catch(() => {});
  phase.value = "preview";
  await nextTick();
  await sol.window.show().catch(() => {});
}

let polling = false;

function startPolling() {
  stopPolling();
  pollTimer = setInterval(async () => {
    if (polling) return;
    polling = true;
    try {
      const current = await sol.screen.record.getCurrent(callOpts());
      if (!current) {
        stopPolling();
        return;
      }
      snapshot.value = current;
      if (current.state === "completed" && current.resultAssetId) {
        stopPolling();
        await loadPreview(current.resultAssetId, current.format, current.byteSize);
        snapshot.value = null;
      } else if (current.state === "failed" || current.state === "cancelled") {
        stopPolling();
        if (current.error) {
          error.value = `${current.error.code}: ${current.error.message}`;
        }
        snapshot.value = null;
        const message = error.value;
        await initOverlaySelection();
        error.value ||= message;
      }
    } catch {
      // Ignore transient poll errors
    } finally {
      polling = false;
    }
  }, 350);
}

function stopPolling() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
  polling = false;
}

async function togglePause() {
  if (!snapshot.value || busy.value) return;
  busy.value = true;
  try {
    if (snapshot.value.state === "paused") {
      await applyPausedSelection();
      snapshot.value = await sol.screen.record.resume(snapshot.value.taskId, callOpts());
    } else {
      snapshot.value = await sol.screen.record.pause(snapshot.value.taskId, callOpts());
    }
    await syncHudInteractiveRect();
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function stopRecording() {
  if (!snapshot.value || busy.value) return;
  busy.value = true;
  stopPolling();
  try {
    const fmt = snapshot.value.format;
    const res = await sol.screen.record.stop(snapshot.value.taskId, callOpts());
    await loadPreview(res.asset.id, fmt, res.asset.byteSize);
    snapshot.value = null;
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    busy.value = false;
  }
}

async function createTrimmedAsset(range: { startMs: number; endMs: number }): Promise<string> {
  if (!previewAssetId.value) throw new Error("无可剪辑的视频");
  const res = await sol.screen.record.trim(
    {
      assetId: previewAssetId.value,
      segments: [{ startMs: Math.round(range.startMs), endMs: Math.round(range.endMs) }],
    },
    callOpts(),
  );
  return res.asset.id;
}

async function copyRecordingToClipboard(range?: { startMs: number; endMs: number } | null) {
  if (!previewAssetId.value || busy.value) return;
  busy.value = true;
  let tempAssetId: string | null = null;
  try {
    const assetId = range ? (tempAssetId = await createTrimmedAsset(range)) : previewAssetId.value;
    await sol.clipboard.writeAsset(assetId, `Sol-recording.${previewFormat.value}`, callOpts());
    await sol.ui.toast({ message: "已复制到剪贴板", tone: "success" });
    await exitPlugin();
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    if (tempAssetId) {
      void sol.assets.release(tempAssetId).catch(() => {});
    }
    busy.value = false;
  }
}

function formatExportFileName(ext: "mp4" | "gif", date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${date.getFullYear()}${pad(date.getMonth() + 1)}${pad(date.getDate())}-${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}`;
  return `${stamp}.${ext}`;
}

async function exportRecording(range?: { startMs: number; endMs: number } | null) {
  if (!previewAssetId.value || busy.value) return;
  busy.value = true;
  let tempAssetId: string | null = null;
  try {
    const assetId = range ? (tempAssetId = await createTrimmedAsset(range)) : previewAssetId.value;
    const ext = previewFormat.value;
    const res = await sol.assets.export(
      assetId,
      { suggestedName: formatExportFileName(ext), format: ext },
      callOpts(),
    );
    if (res.saved) {
      await sol.ui.toast({ message: "录屏已导出保存", tone: "success" });
      await exitPlugin();
    }
  } catch (cause) {
    error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
  } finally {
    if (tempAssetId) {
      void sol.assets.release(tempAssetId).catch(() => {});
    }
    busy.value = false;
  }
}

function handleEscape() {
  if (phase.value === "countdown") {
    cancelCountdown();
  } else if (phase.value === "selecting" || phase.value === "locked") {
    void exitPlugin();
  } else if (phase.value === "preview" && !busy.value) {
    void exitPlugin();
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (
    commandMode.value === "history" ||
    e.key !== "Escape" ||
    e.defaultPrevented ||
    e.isComposing ||
    e.keyCode === 229
  )
    return;
  e.preventDefault();
  e.stopPropagation();
  handleEscape();
}

function onContextMenu(e: MouseEvent) {
  if (commandMode.value === "history") return;
  e.preventDefault();
  if (phase.value === "locked") {
    phase.value = "selecting";
    activeRect.value = null;
  } else if (phase.value === "selecting") {
    void exitPlugin();
  }
}

function resizePreview(direction: WindowResizeDirection) {
  void sol.window.startResize(direction).catch(() => {});
}

const unsubs = [
  sol.lifecycle.onEnter((next) => {
    context.value = next;
    if (next.commandCode === "history") {
      commandMode.value = "history";
      historyRefreshKey.value += 1;
      return;
    }
    commandMode.value = "record";
    void sol.host
      .getCapabilities(["record:trim"], callOpts())
      .then(([status]) => {
        canTrim.value = !!status?.supported && status.authorized;
      })
      .catch(() => {
        canTrim.value = false;
      });
    if (phase.value === "preview" || phase.value === "countdown") {
      return;
    }
    void sol.screen.record
      .getCurrent(callOpts())
      .then((cur) => {
        if (
          cur &&
          (cur.state === "starting" ||
            cur.state === "recording" ||
            cur.state === "paused" ||
            cur.state === "finalizing")
        ) {
          snapshot.value = cur;
          suppressOverlay.value = false;
          phase.value = "recording";
          void syncHudInteractiveRect();
          startPolling();
          return;
        }
        void initOverlaySelection();
      })
      .catch(() => {
        void initOverlaySelection();
      });
  }),
  sol.lifecycle.onLeave(() => {
    selectionSeq++;
    clearDisplaySession();
    frozenFrame = null;
    stopCountdown();
    stopPolling();
    if (phase.value === "selecting" || phase.value === "locked") {
      suppressOverlay.value = true;
      activeRect.value = null;
      hoveredSnap.value = null;
      drawBox.value = null;
    }
  }),
  sol.ui.onDefaultAction((event) => {
    if (event.action === "escape" && commandMode.value !== "history") {
      event.preventDefault();
      handleEscape();
    }
  }),
];

function onWindowResize() {
  viewportW.value = window.innerWidth;
  viewportH.value = window.innerHeight;
}

onMounted(() => {
  void sol.commands.ready().catch(() => {});
  void sol.window.setEscapeEnabled(true).catch(() => {});
  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("contextmenu", onContextMenu);
  window.addEventListener("resize", onWindowResize);
});

onBeforeUnmount(() => {
  clearDisplaySession();
  stopCountdown();
  stopPolling();
  releasePreview();
  window.removeEventListener("keydown", onKeyDown, true);
  window.removeEventListener("contextmenu", onContextMenu);
  window.removeEventListener("resize", onWindowResize);
  for (const off of unsubs) off();
});
</script>

<template>
  <!-- 0. 录屏历史模式 -->
  <HistoryPanel
    v-if="commandMode === 'history'"
    :call-opts="callOpts"
    :refresh-key="historyRefreshKey"
  />

  <!-- 1. 全屏透明选区 / 参数调节 / 倒计时 / 录制中蒙版与悬浮控制条 -->
  <div
    v-else-if="
      !suppressOverlay &&
      (phase === 'selecting' ||
        phase === 'locked' ||
        phase === 'countdown' ||
        phase === 'recording')
    "
    class="fixed inset-0 overflow-hidden select-none"
    :class="
      phase === 'recording'
        ? isPausedRecording() && dragMode
          ? 'pointer-events-auto cursor-move'
          : 'pointer-events-none'
        : 'cursor-crosshair'
    "
    @pointerdown="(phase !== 'recording' || isPausedRecording()) && onOverlayPointerDown($event)"
    @pointermove="(phase !== 'recording' || isPausedRecording()) && onOverlayPointerMove($event)"
    @pointerup="(phase !== 'recording' || isPausedRecording()) && onOverlayPointerUp($event)"
    @pointercancel="(phase !== 'recording' || isPausedRecording()) && onOverlayPointerUp($event)"
  >
    <div
      v-if="phase !== 'recording' && !displaySwitchingMask"
      :key="display?.id ?? 'none'"
      v-frozen-frame
      class="pointer-events-none fixed inset-0 [&>canvas]:size-full"
    />
    <div v-if="!shownRect" class="pointer-events-none fixed inset-0 bg-black/42" />

    <!-- 选区外四面半透明蒙版 -->
    <template v-if="maskCutout">
      <div
        class="pointer-events-none fixed top-0 right-0 left-0 bg-black/42"
        :style="{ height: `${Math.max(0, maskCutout.top)}px` }"
      />
      <div
        class="pointer-events-none fixed right-0 bottom-0 left-0 bg-black/42"
        :style="{ top: `${maskCutout.top + maskCutout.height}px` }"
      />
      <div
        class="pointer-events-none fixed left-0 bg-black/42"
        :style="{
          top: `${maskCutout.top}px`,
          height: `${maskCutout.height}px`,
          width: `${Math.max(0, maskCutout.left)}px`,
        }"
      />
      <div
        class="pointer-events-none fixed right-0 bg-black/42"
        :style="{
          top: `${maskCutout.top}px`,
          height: `${maskCutout.height}px`,
          left: `${maskCutout.left + maskCutout.width}px`,
        }"
      />
    </template>

    <div
      v-if="phase === 'selecting' && !drawBox"
      class="pointer-events-none fixed top-4 left-1/2 z-20 -translate-x-1/2 rounded-full border border-border bg-popover/90 px-3.5 py-1.5 text-xs text-popover-foreground shadow-lg backdrop-blur-md"
    >
      点击自动吸附窗口，或拖拽框选录制区域，Esc 取消
    </div>

    <!-- 选区矩形与 8 向缩放锚点 -->
    <div
      v-if="shownRect"
      data-selbox="1"
      class="fixed"
      :class="{
        'cursor-move': phase === 'locked' || isPausedRecording(),
        'pointer-events-auto': isPausedRecording(),
      }"
      :style="{
        left: `${shownRect.left}px`,
        top: `${shownRect.top}px`,
        width: `${shownRect.width}px`,
        height: `${shownRect.height}px`,
      }"
    >
      <SelectionBorder :width="shownRect.width" :height="shownRect.height" :outset="borderOutset" />
      <template v-if="phase === 'locked'">
        <div
          v-for="dir in ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']"
          :key="dir"
          :data-dir="dir"
          class="absolute size-2.5 rounded-full border-[1.5px] border-zinc-950 bg-white shadow-[0_0_0_1px_rgba(255,255,255,0.88),0_1px_3px_rgba(0,0,0,0.45)]"
          :style="{
            top: dir.includes('n') ? '-5px' : dir.includes('s') ? 'auto' : 'calc(50% - 5px)',
            bottom: dir.includes('s') ? '-5px' : 'auto',
            left: dir.includes('w') ? '-5px' : dir.includes('e') ? 'auto' : 'calc(50% - 5px)',
            right: dir.includes('e') ? '-5px' : 'auto',
            cursor:
              dir === 'nw' || dir === 'se'
                ? 'nwse-resize'
                : dir === 'ne' || dir === 'sw'
                  ? 'nesw-resize'
                  : dir === 'n' || dir === 's'
                    ? 'ns-resize'
                    : 'ew-resize',
          }"
        />
      </template>
    </div>

    <!-- 尺寸徽章（录制中隐藏，避免靠近屏幕顶边时落在录制画面内） -->
    <div
      v-if="shownRect && phase !== 'recording'"
      class="pointer-events-none fixed z-25 rounded-md border border-border bg-popover/92 px-2 py-0.5 font-mono text-[11px] text-popover-foreground shadow-lg backdrop-blur-sm"
      :style="badgeStyle"
    >
      {{ shownPhys.width }} × {{ shownPhys.height }}
    </div>

    <!-- 底部参数操作栏 -->
    <SelectionToolbar
      v-if="phase === 'locked' && activeRect"
      :phys-width="shownPhys.width"
      :phys-height="shownPhys.height"
      :ratio="ratio"
      :fps="fps"
      :format="format"
      :system-audio="systemAudio"
      :microphone="microphone"
      :microphone-device-id="microphoneDeviceId"
      :include-cursor="includeCursor"
      :mic-devices="micDevices"
      :style-pos="toolbarStyle"
      :open-upward="toolbarOpenUpward"
      @update:size="onUpdateSize"
      @update:ratio="onUpdateRatio"
      @update:fps="fps = $event"
      @update:format="onUpdateFormat"
      @update:system-audio="systemAudio = $event"
      @update:microphone="
        (enabled, devId) => {
          microphone = enabled;
          microphoneDeviceId = devId;
        }
      "
      @update:include-cursor="includeCursor = $event"
      @start="startCountdown"
      @cancel="exitPlugin"
    />

    <!-- 3-2-1 圆形倒计时 -->
    <div
      v-if="phase === 'countdown'"
      class="fixed z-35 flex flex-col items-center gap-2.5"
      :style="countdownStyle"
      @pointerdown.stop
    >
      <div
        class="flex size-24 flex-col items-center justify-center rounded-full border border-white/15 bg-zinc-900/80 text-white shadow-2xl backdrop-blur-md"
      >
        <span class="font-mono text-4xl leading-none font-semibold tabular-nums">
          {{ countdownNum }}
        </span>
        <div class="mt-1.5 flex items-center gap-2.5 text-[11px] text-white/85">
          <button type="button" class="hover:text-white hover:underline" @click="cancelCountdown">
            取消
          </button>
          <span class="text-white/35">|</span>
          <button type="button" class="hover:text-white hover:underline" @click="beginRecording">
            跳过
          </button>
        </div>
      </div>
      <div class="flex gap-2 rounded-full bg-zinc-900/75 px-2.5 py-1 text-xs text-white/90">
        <span>{{ format.toUpperCase() }}</span
        ><span>{{ fps }}fps</span>
      </div>
    </div>

    <!-- 2. 录制中：插件自渲染圆角悬浮控制条 -->
    <div
      v-if="phase === 'recording' && snapshot"
      class="pointer-events-auto fixed z-40 h-[50px] w-[252px] p-0.5"
      :style="{ left: `${hudPos.x}px`, top: `${hudPos.y}px` }"
    >
      <div
        class="flex h-full w-full items-center justify-between gap-2 rounded-xl border border-border bg-background/95 px-3 shadow-lg backdrop-blur-md select-none"
      >
        <span
          class="flex-1 cursor-grab font-mono text-sm font-medium tabular-nums active:cursor-grabbing"
          @pointerdown="onHudPointerDown"
          @pointermove="onHudPointerMove"
          @pointerup="onHudPointerUp"
          @pointercancel="onHudPointerUp"
        >
          {{ formatDuration(snapshot?.elapsedMs || 0) }}
        </span>

        <button
          type="button"
          class="inline-flex size-7 items-center justify-center rounded-full border border-border bg-background hover:bg-accent disabled:opacity-50"
          :title="snapshot?.state === 'paused' ? '继续录制' : '暂停'"
          :disabled="busy || snapshot?.state === 'finalizing'"
          @click="togglePause"
        >
          <Play v-if="snapshot?.state === 'paused'" class="size-3.5" />
          <Pause v-else class="size-3.5" />
        </button>

        <button
          type="button"
          class="inline-flex h-7 items-center gap-1.5 rounded-lg border border-border bg-background px-2.5 text-xs font-medium hover:bg-accent disabled:opacity-50"
          :disabled="busy || snapshot?.state === 'finalizing'"
          @click="stopRecording"
        >
          <span class="size-2 rounded-full bg-red-500" />
          <span>{{ snapshot?.state === "finalizing" ? "封装中" : "结束录制" }}</span>
        </button>
      </div>
    </div>
  </div>

  <!-- 3. 录制完成：图2 预览 + 帧时间轴 + 复制/导出 -->
  <div v-else-if="phase === 'preview'" class="h-full w-full p-2">
    <PreviewPanel
      :preview-url="previewUrl"
      :preview-format="previewFormat"
      :can-trim="canTrim"
      :preview-bytes="previewBytes"
      :busy="busy"
      @copy="copyRecordingToClipboard"
      @export="exportRecording"
      @minimize="void sol.window.minimize().catch(() => {})"
      @drag="void sol.window.startDragging().catch(() => {})"
      @resize="resizePreview"
      @reselect="initOverlaySelection"
      @close="exitPlugin"
      @discard="discardAndExit"
    />
  </div>

  <!-- 错误浮层（仅异常时显示） -->
  <div
    v-if="error"
    role="alert"
    class="fixed top-4 right-4 z-50 flex max-w-md items-center gap-2 rounded-lg border border-destructive/40 bg-background/95 px-3 py-2 text-xs text-destructive shadow-xl"
  >
    <span class="break-all">{{ error }}</span>
    <button type="button" class="shrink-0 underline" @click="error = ''">关闭</button>
  </div>
</template>
