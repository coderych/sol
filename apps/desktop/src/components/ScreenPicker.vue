<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type { CaptureSelectionRequest, Point } from "@sol/core";
import {
  draggedRegion,
  intersects,
  moveRegion,
  physicalPoint,
  imageViewport,
  type PickerSetup,
} from "@/lib/screen-selection";

const { setup } = defineProps<{ setup: PickerSetup }>();
const root = ref<HTMLElement>();
const viewport = ref({ width: window.innerWidth, height: window.innerHeight });
const selected = ref<CaptureSelectionRequest | null>(
  setup.mode === "display"
    ? { sourceId: setup.display.id, mode: "display", rect: setup.display.bounds }
    : null,
);
const error = ref("");
const busy = ref(false);
let start: Point | null = null;
const label = (zh: string, en: string) => (setup.english ? en : zh);
const windows = computed(() =>
  setup.sources.filter(
    (source) => source.kind === "window" && intersects(source.bounds, setup.display.bounds),
  ),
);
const area = computed(() =>
  setup.preview
    ? imageViewport(setup.display.bounds, viewport.value)
    : { x: 0, y: 0, ...viewport.value },
);
const previewStyle = computed(() => ({
  left: `${area.value.x}px`,
  top: `${area.value.y}px`,
  width: `${area.value.width}px`,
  height: `${area.value.height}px`,
}));
const style = computed(() => {
  if (!selected.value) return {};
  const rect = selected.value.rect;
  const bounds = setup.display.bounds;
  return {
    left: `${area.value.x + ((rect.x - bounds.x) * area.value.width) / bounds.width}px`,
    top: `${area.value.y + ((rect.y - bounds.y) * area.value.height) / bounds.height}px`,
    width: `${(rect.width * area.value.width) / bounds.width}px`,
    height: `${(rect.height * area.value.height) / bounds.height}px`,
  };
});
function resize() {
  viewport.value = { width: window.innerWidth, height: window.innerHeight };
}
function point(event: PointerEvent) {
  return physicalPoint(
    setup.display.bounds,
    { x: event.clientX - area.value.x, y: event.clientY - area.value.y },
    area.value,
  );
}
function chooseWindow(id: string) {
  const source = windows.value.find((source) => source.id === id);
  if (source) selected.value = { sourceId: id, mode: "window", rect: source.bounds };
}
function pointerDown(event: PointerEvent) {
  if (event.button !== 0 || busy.value) return;
  root.value?.focus();
  if (setup.mode === "region") {
    start = point(event);
    selected.value = null;
    root.value?.setPointerCapture(event.pointerId);
  } else pointerMove(event);
}
function pointerMove(event: PointerEvent) {
  if (busy.value) return;
  const current = point(event);
  if (setup.mode === "region" && start) {
    const rect = draggedRegion(start, current);
    selected.value = rect ? { sourceId: setup.display.id, mode: "region", rect } : null;
  } else if (setup.mode === "window") {
    const source = windows.value.find(
      ({ bounds }) =>
        current.x >= bounds.x &&
        current.y >= bounds.y &&
        current.x < bounds.x + bounds.width &&
        current.y < bounds.y + bounds.height,
    );
    if (source) chooseWindow(source.id);
    else selected.value = null;
  }
}
function pointerUp(event: PointerEvent) {
  if (setup.mode === "region") {
    pointerMove(event);
    start = null;
  } else if (selected.value && event.button === 0) void submit();
}
async function command(action: "select" | "cancel") {
  if (busy.value || (action === "select" && !selected.value)) return;
  busy.value = true;
  try {
    await invoke("screen_picker", {
      action,
      selection: action === "select" ? selected.value : null,
    });
  } catch {
    error.value = label(
      "选择已失效，请取消后重试",
      "The selection is no longer available. Cancel and try again.",
    );
    busy.value = false;
  }
}
function submit() {
  return command("select");
}
function keyboard(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    void command("cancel");
    return;
  }
  if (event.target !== root.value || busy.value) return;
  if (event.key === "Enter") {
    event.preventDefault();
    void submit();
    return;
  }
  const direction = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[
    event.key
  ];
  if (!direction) return;
  event.preventDefault();
  if (setup.mode === "window") {
    const index = windows.value.findIndex((source) => source.id === selected.value?.sourceId);
    const source =
      windows.value[
        (index + (direction[0]! + direction[1]! > 0 ? 1 : -1) + windows.value.length) %
          windows.value.length
      ];
    if (source) chooseWindow(source.id);
  } else if (setup.mode === "region") {
    const bounds = setup.display.bounds;
    const rect = selected.value?.rect ?? {
      x: bounds.x + Math.floor(bounds.width / 4),
      y: bounds.y + Math.floor(bounds.height / 4),
      width: Math.max(1, Math.floor(bounds.width / 2)),
      height: Math.max(1, Math.floor(bounds.height / 2)),
    };
    const step = event.shiftKey ? 10 : 1;
    selected.value = {
      sourceId: setup.display.id,
      mode: "region",
      rect: moveRegion(rect, bounds, direction[0]! * step, direction[1]! * step, event.ctrlKey),
    };
  }
}
onMounted(async () => {
  window.addEventListener("resize", resize);
  root.value?.focus();
  try {
    await invoke("screen_picker", { action: "ready" });
  } catch {
    error.value = label("无法打开选择界面", "Unable to open the selection interface.");
  }
});
onBeforeUnmount(() => window.removeEventListener("resize", resize));
</script>

<template>
  <main
    ref="root"
    class="capture-picker"
    tabindex="0"
    :aria-label="label('选择捕获区域', 'Select capture area')"
    @pointerdown="pointerDown"
    @pointermove="pointerMove"
    @pointerup="pointerUp"
    @pointercancel="start = null"
    @keydown="keyboard"
  >
    <img
      v-if="setup.preview"
      class="capture-preview"
      :src="setup.preview"
      :style="previewStyle"
      alt=""
      draggable="false"
    />
    <div v-if="selected" class="capture-outline" :style="style" aria-hidden="true" />
    <section class="capture-controls" @pointerdown.stop @pointermove.stop @pointerup.stop>
      <div class="capture-heading">
        Sol <span>{{ label("屏幕捕获", "Screen capture") }}</span>
      </div>
      <p v-if="setup.mode === 'region'">
        {{
          label(
            "拖动选择区域 · 方向键移动 · Ctrl + 方向键调整大小",
            "Drag to select · Arrows to move · Ctrl + arrows to resize",
          )
        }}
      </p>
      <p v-else-if="setup.mode === 'window'">
        {{ label("点击窗口 · 方向键切换窗口", "Click a window · Arrows to switch windows") }}
      </p>
      <p v-else>
        {{ label("点击或按 Enter 选择此显示器", "Click or press Enter to select this display") }}
      </p>
      <div class="capture-actions">
        <output aria-live="polite">{{
          selected
            ? `${selected.rect.width} × ${selected.rect.height} px`
            : label("尚未选择", "No selection")
        }}</output>
        <button type="button" :disabled="busy" @click="command('cancel')">
          {{ label("取消", "Cancel") }} <kbd>Esc</kbd>
        </button>
        <button type="button" class="capture-confirm" :disabled="busy || !selected" @click="submit">
          {{ label("确认选区", "Confirm") }} <kbd>↵</kbd>
        </button>
      </div>
      <p v-if="error" role="alert">{{ error }}</p>
    </section>
  </main>
</template>

<style scoped>
.capture-picker {
  position: fixed;
  inset: 0;
  overflow: hidden;
  outline: none;
  cursor: crosshair;
  background: rgb(10 17 25 / 12%);
  color: #f5f7fa;
  touch-action: none;
}
.capture-preview {
  position: absolute;
  pointer-events: none;
  user-select: none;
}
.capture-outline {
  position: absolute;
  box-sizing: border-box;
  border: 2px solid #e8ffaf;
  box-shadow: 0 0 0 100000px rgb(8 14 22 / 40%) !important;
  pointer-events: none;
}
.capture-controls {
  position: absolute;
  top: 24px;
  left: 50%;
  transform: translateX(-50%);
  width: max-content;
  max-width: calc(100% - 48px);
  padding: 16px 18px;
  background: #17212d;
  border: 1px solid #42505f;
  border-radius: 12px;
  cursor: default;
  font-size: 13px;
}
.capture-heading {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: 16px;
  font-weight: 700;
  letter-spacing: 0.04em;
}
.capture-heading span {
  font-size: 12px;
  letter-spacing: 0;
  color: #b6c2ce;
  font-weight: 400;
}
.capture-controls p {
  margin: 10px 0;
  color: #c3ccd5;
}
.capture-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}
.capture-actions output {
  flex: 1;
  min-width: 130px;
  font-variant-numeric: tabular-nums;
  font-family: Consolas, monospace;
}
.capture-actions button {
  min-height: 34px;
  border: 1px solid #596675;
  border-radius: 6px;
  padding: 6px 10px;
  color: #f5f7fa;
  background: #253342;
  cursor: pointer;
  font: inherit;
}
.capture-actions button.capture-confirm {
  background: #e8ffaf;
  border-color: #e8ffaf;
  color: #152013;
}
.capture-actions button:focus-visible {
  outline: 2px solid #fff;
  outline-offset: 3px;
}
.capture-actions button:disabled {
  opacity: 0.4;
  cursor: default;
}
kbd {
  margin-left: 6px;
  font-size: 11px;
  font-family: inherit;
  opacity: 0.65;
}
</style>
