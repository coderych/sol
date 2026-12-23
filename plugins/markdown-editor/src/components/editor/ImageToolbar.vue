<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import type { ImageAlign, ImageStyle } from "../../lib/image-meta.js";

const props = defineProps<{
  top: number;
  left: number;
  src: string;
  isLocalAsset: boolean;
  width: number;
  height: number;
  naturalWidth: number;
  naturalHeight: number;
  maxWidth: number;
  align: ImageAlign;
  styleKind: ImageStyle;
  link: string;
  hasCaption: boolean;
  cropping: boolean;
}>();

const emit = defineEmits<{
  rotate: [];
  "toggle-crop": [];
  resize: [payload: { width: number; height?: number }];
  "update-link": [payload: { src: string; link: string }];
  "toggle-caption": [];
  "set-align": [align: ImageAlign];
  "set-style": [style: ImageStyle];
  "sync-style-all": [];
  "sync-width-all": [];
  remove: [];
  "restore-focus": [];
}>();

type OpenPanel = null | "size" | "link" | "align" | "style" | "sync";

const openPanel = ref<OpenPanel>(null);
const draftWidth = ref(0);
const draftHeight = ref(0);
const lockRatio = ref(true);
const draftSrc = ref("");
const draftLink = ref("");
const linkInputRef = ref<HTMLInputElement | null>(null);
const widthInputRef = ref<HTMLInputElement | null>(null);

const aspectRatio = computed(() => {
  if (props.naturalWidth > 0 && props.naturalHeight > 0) {
    return props.naturalWidth / props.naturalHeight;
  }
  if (props.width > 0 && props.height > 0) {
    return props.width / props.height;
  }
  return 1;
});

watch(
  () => [props.width, props.height, props.src, props.link],
  () => {
    if (openPanel.value !== "size") {
      draftWidth.value = Math.round(props.width || props.naturalWidth || 320);
      draftHeight.value = Math.round(props.height || props.naturalHeight || 200);
    }
    if (openPanel.value !== "link") {
      draftSrc.value = props.src;
      draftLink.value = props.link;
    }
  },
  { immediate: true },
);

function togglePanel(panel: Exclude<OpenPanel, null>): void {
  if (openPanel.value === panel) {
    openPanel.value = null;
    return;
  }
  openPanel.value = panel;
  if (panel === "size") {
    draftWidth.value = Math.round(props.width || props.naturalWidth || 320);
    draftHeight.value = Math.round(props.height || props.naturalHeight || 200);
    void nextTick(() => {
      widthInputRef.value?.focus();
      widthInputRef.value?.select();
    });
  } else if (panel === "link") {
    draftSrc.value = props.src;
    draftLink.value = props.link;
    void nextTick(() => {
      linkInputRef.value?.focus();
      linkInputRef.value?.select();
    });
  }
}

function onWidthInput(event: Event): void {
  const val = Number((event.target as HTMLInputElement).value);
  if (!Number.isFinite(val)) return;
  draftWidth.value = val;
  if (lockRatio.value && val > 0) {
    draftHeight.value = Math.max(1, Math.round(val / aspectRatio.value));
  }
}

function onHeightInput(event: Event): void {
  const val = Number((event.target as HTMLInputElement).value);
  if (!Number.isFinite(val)) return;
  draftHeight.value = val;
  if (lockRatio.value && val > 0) {
    draftWidth.value = Math.max(1, Math.round(val * aspectRatio.value));
  }
}

function applySize(): void {
  const w = Math.max(
    36,
    Math.min(Math.round(draftWidth.value || 320), Math.max(props.maxWidth, 36)),
  );
  if (lockRatio.value) {
    emit("resize", { width: w });
  } else {
    const h = Math.max(36, Math.min(Math.round(draftHeight.value || 200), 2400));
    emit("resize", { width: w, height: h });
  }
  openPanel.value = null;
}

function applyPresetPercent(percent: number): void {
  const w = Math.max(36, Math.round((props.maxWidth || 720) * (percent / 100)));
  draftWidth.value = w;
  draftHeight.value = Math.max(1, Math.round(w / aspectRatio.value));
  emit("resize", { width: w });
  openPanel.value = null;
}

function applyNaturalSize(): void {
  const w = Math.max(
    36,
    Math.min(props.naturalWidth || props.maxWidth || 640, props.maxWidth || 960),
  );
  draftWidth.value = w;
  draftHeight.value = Math.max(1, Math.round(w / aspectRatio.value));
  emit("resize", { width: w });
  openPanel.value = null;
}

function applyLink(): void {
  emit("update-link", {
    src: props.isLocalAsset ? props.src : draftSrc.value.trim() || props.src,
    link: draftLink.value.trim(),
  });
  openPanel.value = null;
}

function pickAlign(align: ImageAlign): void {
  emit("set-align", align);
  openPanel.value = null;
}

function pickStyle(style: ImageStyle): void {
  emit("set-style", style);
  openPanel.value = null;
}

function pickSync(kind: "style" | "width"): void {
  if (kind === "style") emit("sync-style-all");
  else emit("sync-width-all");
  openPanel.value = null;
}

function closePanels(restoreFocus = false): void {
  openPanel.value = null;
  if (restoreFocus) emit("restore-focus");
}

defineExpose({ closePanels });
</script>

<template>
  <div
    class="sol-img-toolbar"
    :style="{ top: `${top}px`, left: `${left}px` }"
    role="toolbar"
    aria-label="图片工具栏"
    @mousedown.stop
    @click.stop
  >
    <!-- 旋转 90° -->
    <button
      type="button"
      class="sol-img-tb-btn"
      title="向右旋转 90°"
      @mousedown.prevent
      @click="emit('rotate')"
    >
      <svg viewBox="0 0 18 18" aria-hidden="true">
        <path
          d="M11.8 4.2A4.8 4.8 0 0 1 14 8.2v3.3a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8.2A2 2 0 0 1 6 6.2h5.2"
          fill="none"
          stroke="currentColor"
          stroke-width="1.45"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
        <path
          d="M9.6 3.7L12 6.2L9.6 8.5"
          fill="none"
          stroke="currentColor"
          stroke-width="1.45"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    </button>

    <!-- 裁剪 -->
    <button
      type="button"
      class="sol-img-tb-btn"
      :class="{ 'is-active': cropping }"
      title="裁剪图片"
      @mousedown.prevent
      @click="
        openPanel = null;
        emit('toggle-crop');
      "
    >
      <svg viewBox="0 0 18 18" aria-hidden="true">
        <path
          d="M5.2 2.5v9.3a1 1 0 0 0 1 1h9.3M2.5 5.2h9.3a1 1 0 0 1 1 1v9.3"
          fill="none"
          stroke="currentColor"
          stroke-width="1.45"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    </button>

    <!-- 宽高 -->
    <div class="sol-img-tb-group">
      <button
        type="button"
        class="sol-img-tb-btn has-label"
        :class="{ 'is-active': openPanel === 'size' }"
        title="调整宽高"
        @mousedown.prevent
        @click="togglePanel('size')"
      >
        <svg viewBox="0 0 18 18" aria-hidden="true">
          <path
            d="M3.5 3.5v11h11v-3h-8v-8h-3z"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linejoin="round"
          />
          <path
            d="M3.5 6.8h1.8M3.5 9.6h1.8M9.2 14.5v-1.8M11.8 14.5v-1.8"
            fill="none"
            stroke="currentColor"
            stroke-width="1.3"
            stroke-linecap="round"
          />
        </svg>
        <span>宽高</span>
      </button>

      <div v-if="openPanel === 'size'" class="sol-img-tb-dropdown is-size" @mousedown.stop>
        <form class="sol-img-size-form" @submit.prevent="applySize">
          <div class="sol-img-size-row">
            <label class="sol-img-size-field">
              <span>宽</span>
              <input
                ref="widthInputRef"
                type="number"
                min="36"
                :max="Math.max(maxWidth, 1600)"
                :value="draftWidth"
                @input="onWidthInput"
              />
            </label>
            <button
              type="button"
              class="sol-img-lock-btn"
              :class="{ 'is-locked': lockRatio }"
              :title="lockRatio ? '已锁定宽高比（点击解锁）' : '已解锁宽高比（点击锁定）'"
              @mousedown.prevent
              @click="lockRatio = !lockRatio"
            >
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path
                  v-if="lockRatio"
                  d="M5 7V5.5a3 3 0 0 1 6 0V7M4 7h8a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.4"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
                <path
                  v-else
                  d="M11 7V5.5a3 3 0 0 0-5.4-1.8M4 7h8a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.4"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
              </svg>
            </button>
            <label class="sol-img-size-field">
              <span>高</span>
              <input
                type="number"
                min="36"
                max="2400"
                :value="draftHeight"
                @input="onHeightInput"
              />
            </label>
          </div>
          <div class="sol-img-size-presets">
            <button type="button" @mousedown.prevent @click="applyPresetPercent(25)">25%</button>
            <button type="button" @mousedown.prevent @click="applyPresetPercent(50)">50%</button>
            <button type="button" @mousedown.prevent @click="applyPresetPercent(75)">75%</button>
            <button type="button" @mousedown.prevent @click="applyPresetPercent(100)">100%</button>
            <button type="button" @mousedown.prevent @click="applyNaturalSize">原始</button>
          </div>
          <div class="sol-img-panel-actions">
            <button
              type="button"
              class="sol-img-panel-btn"
              @mousedown.prevent
              @click="closePanels(true)"
            >
              取消
            </button>
            <button type="submit" class="sol-img-panel-btn is-primary" @mousedown.prevent>
              应用
            </button>
          </div>
        </form>
      </div>
    </div>

    <span class="sol-img-tb-sep" aria-hidden="true" />

    <!-- 链接 -->
    <div class="sol-img-tb-group">
      <button
        type="button"
        class="sol-img-tb-btn"
        :class="{ 'is-active': openPanel === 'link' || Boolean(link) }"
        title="图片链接"
        @mousedown.prevent
        @click="togglePanel('link')"
      >
        <svg viewBox="0 0 18 18" aria-hidden="true">
          <path
            d="M7.6 10.4a3.2 3.2 0 0 0 4.5 0l2.1-2.1a3.2 3.2 0 0 0-4.5-4.5L8.5 5M10.4 7.6a3.2 3.2 0 0 0-4.5 0L3.8 9.7a3.2 3.2 0 1 0 4.5 4.5L9.5 13"
            fill="none"
            stroke="currentColor"
            stroke-width="1.45"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>

      <div v-if="openPanel === 'link'" class="sol-img-tb-dropdown is-link" @mousedown.stop>
        <form class="sol-img-link-form" @submit.prevent="applyLink">
          <label class="sol-img-link-field">
            <span>点击跳转链接</span>
            <input
              ref="linkInputRef"
              v-model="draftLink"
              type="text"
              placeholder="https://example.com"
            />
          </label>
          <label v-if="!isLocalAsset" class="sol-img-link-field">
            <span>图片地址</span>
            <input v-model="draftSrc" type="text" placeholder="https://..." />
          </label>
          <div class="sol-img-panel-actions">
            <button
              v-if="link"
              type="button"
              class="sol-img-panel-btn is-danger"
              @mousedown.prevent
              @click="
                draftLink = '';
                applyLink();
              "
            >
              清除链接
            </button>
            <button
              type="button"
              class="sol-img-panel-btn"
              @mousedown.prevent
              @click="closePanels(true)"
            >
              取消
            </button>
            <button type="submit" class="sol-img-panel-btn is-primary" @mousedown.prevent>
              确定
            </button>
          </div>
        </form>
      </div>
    </div>

    <!-- 描述 -->
    <button
      type="button"
      class="sol-img-tb-btn has-label"
      :class="{ 'is-active': hasCaption }"
      title="添加或编辑图片描述"
      @mousedown.prevent
      @click="
        openPanel = null;
        emit('toggle-caption');
      "
    >
      <svg viewBox="0 0 18 18" aria-hidden="true">
        <path
          d="M3 4.5h12M3 8.2h12M3 11.9h7.5M3 15h4.5"
          fill="none"
          stroke="currentColor"
          stroke-width="1.45"
          stroke-linecap="round"
        />
      </svg>
      <span>描述</span>
    </button>

    <span class="sol-img-tb-sep" aria-hidden="true" />

    <!-- 对齐方式 -->
    <div class="sol-img-tb-group">
      <button
        type="button"
        class="sol-img-tb-btn has-caret"
        :class="{ 'is-active': openPanel === 'align' }"
        title="对齐方式"
        @mousedown.prevent
        @click="togglePanel('align')"
      >
        <svg viewBox="0 0 18 18" aria-hidden="true">
          <path
            v-if="align === 'center'"
            d="M3 4.5h12M5 9h8M4 13.5h10"
            fill="none"
            stroke="currentColor"
            stroke-width="1.45"
            stroke-linecap="round"
          />
          <path
            v-else-if="align === 'right'"
            d="M3 4.5h12M7 9h8M5 13.5h10"
            fill="none"
            stroke="currentColor"
            stroke-width="1.45"
            stroke-linecap="round"
          />
          <path
            v-else
            d="M3 4.5h12M3 9h8M3 13.5h10"
            fill="none"
            stroke="currentColor"
            stroke-width="1.45"
            stroke-linecap="round"
          />
        </svg>
        <svg class="sol-img-tb-caret" viewBox="0 0 12 12" aria-hidden="true">
          <path
            d="M3 4.5L6 7.5L9 4.5"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>

      <div v-if="openPanel === 'align'" class="sol-img-tb-dropdown is-menu" @mousedown.stop>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': align === 'left' }"
          @mousedown.prevent
          @click="pickAlign('left')"
        >
          <span class="sol-img-menu-check">{{ align === "left" ? "✓" : "" }}</span>
          <span>左对齐</span>
        </button>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': align === 'center' }"
          @mousedown.prevent
          @click="pickAlign('center')"
        >
          <span class="sol-img-menu-check">{{ align === "center" ? "✓" : "" }}</span>
          <span>居中对齐</span>
        </button>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': align === 'right' }"
          @mousedown.prevent
          @click="pickAlign('right')"
        >
          <span class="sol-img-menu-check">{{ align === "right" ? "✓" : "" }}</span>
          <span>右对齐</span>
        </button>
      </div>
    </div>

    <!-- 样式 -->
    <div class="sol-img-tb-group">
      <button
        type="button"
        class="sol-img-tb-btn has-label has-caret"
        :class="{ 'is-active': openPanel === 'style' || styleKind !== 'none' }"
        title="图片样式"
        @mousedown.prevent
        @click="togglePanel('style')"
      >
        <svg viewBox="0 0 18 18" aria-hidden="true">
          <rect
            x="3"
            y="3"
            width="8.5"
            height="8.5"
            rx="1.6"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
          />
          <path
            d="M11.5 6.5h2a1.5 1.5 0 0 1 1.5 1.5v5.5a1.5 1.5 0 0 1-1.5 1.5H8a1.5 1.5 0 0 1-1.5-1.5v-2"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
          />
        </svg>
        <span>样式</span>
        <svg class="sol-img-tb-caret" viewBox="0 0 12 12" aria-hidden="true">
          <path
            d="M3 4.5L6 7.5L9 4.5"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>

      <div v-if="openPanel === 'style'" class="sol-img-tb-dropdown is-menu" @mousedown.stop>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': styleKind === 'none' }"
          @mousedown.prevent
          @click="pickStyle('none')"
        >
          <span class="sol-img-menu-check">{{ styleKind === "none" ? "✓" : "" }}</span>
          <span>无样式</span>
        </button>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': styleKind === 'border' }"
          @mousedown.prevent
          @click="pickStyle('border')"
        >
          <span class="sol-img-menu-check">{{ styleKind === "border" ? "✓" : "" }}</span>
          <span>图片描边</span>
        </button>
        <button
          type="button"
          class="sol-img-menu-item"
          :class="{ 'is-selected': styleKind === 'shadow' }"
          @mousedown.prevent
          @click="pickStyle('shadow')"
        >
          <span class="sol-img-menu-check">{{ styleKind === "shadow" ? "✓" : "" }}</span>
          <span>图片阴影</span>
        </button>
      </div>
    </div>

    <!-- 同步到全文 -->
    <div class="sol-img-tb-group">
      <button
        type="button"
        class="sol-img-tb-btn has-caret"
        :class="{ 'is-active': openPanel === 'sync' }"
        title="同步图片样式或宽度到全文"
        @mousedown.prevent
        @click="togglePanel('sync')"
      >
        <svg viewBox="0 0 18 18" aria-hidden="true">
          <path
            d="M11.5 3.2H5.5a1.5 1.5 0 0 0-1.5 1.5v8.6a1.5 1.5 0 0 0 1.5 1.5h7a1.5 1.5 0 0 0 1.5-1.5V8.5"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
          />
          <path
            d="M8 9.2l2.1 2.1L15 5.4"
            fill="none"
            stroke="currentColor"
            stroke-width="1.45"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
        <svg class="sol-img-tb-caret" viewBox="0 0 12 12" aria-hidden="true">
          <path
            d="M3 4.5L6 7.5L9 4.5"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>

      <div v-if="openPanel === 'sync'" class="sol-img-tb-dropdown is-menu is-right" @mousedown.stop>
        <button
          type="button"
          class="sol-img-menu-item no-check"
          @mousedown.prevent
          @click="pickSync('style')"
        >
          <span>同步图片样式到全文</span>
        </button>
        <button
          type="button"
          class="sol-img-menu-item no-check"
          @mousedown.prevent
          @click="pickSync('width')"
        >
          <span>同步图片宽度到全文</span>
        </button>
      </div>
    </div>

    <span class="sol-img-tb-sep" aria-hidden="true" />

    <!-- 删除 -->
    <button
      type="button"
      class="sol-img-tb-btn is-danger"
      title="删除图片 (Backspace)"
      @mousedown.prevent
      @click="emit('remove')"
    >
      <svg viewBox="0 0 18 18" aria-hidden="true">
        <path
          d="M3.8 5.2h10.4M7 5.2V3.8a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.4M5.4 5.2l.6 8.8a1.2 1.2 0 0 0 1.2 1.1h3.6a1.2 1.2 0 0 0 1.2-1.1l.6-8.8"
          fill="none"
          stroke="currentColor"
          stroke-width="1.35"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    </button>
  </div>
</template>
