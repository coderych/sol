<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  PhCornersOut as Maximize,
  PhCornersIn as Minimize,
  PhGearSix,
  PhMinus as Minus,
  PhX as X,
  PhArrowSquareOut,
  PhArrowSquareIn,
  PhPushPin,
  PhPushPinSlash,
} from "@phosphor-icons/vue";
import { useHeaderContext, type HeaderContext } from "@/lib/header-context";
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";
import type { HeaderKeyEvent } from "@sol/core";

const props = defineProps<{ context?: HeaderContext }>();
const emit = defineEmits<{
  action: [id: string];
  subInput: [value: string, submit: boolean];
}>();
const EMPTY_CONTEXT: HeaderContext = {
  name: "",
  iconUrl: null,
  presentation: "embedded",
  subInput: null,
  actions: [],
};
const controller = useHeaderContext();
const context = computed(() => props.context ?? controller?.context.value ?? EMPTY_CONTEXT);
const detached = computed(() => context.value.presentation === "detached");
const chrome = computed(() => context.value.chrome ?? "host");
const isMac = computed(() => /\bMac/i.test(navigator.userAgent));
const safeAreaLeft = computed(() => Math.max(0, context.value.safeAreaLeft ?? 0));
const headerStyle = computed(() =>
  chrome.value === "system" && safeAreaLeft.value > 0
    ? { paddingLeft: `${safeAreaLeft.value}px` }
    : undefined,
);
const name = computed(() => context.value.name);
const title = computed(() => context.value.title?.trim() || name.value);
const iconUrl = computed(() => context.value.iconUrl);
const contextLabel = computed(() => context.value.contextLabel);
const icons: Record<string, unknown> = {
  attach: PhArrowSquareIn,
  separate: PhArrowSquareOut,
  pin: PhPushPin,
  unpin: PhPushPinSlash,
  settings: PhGearSix,
};
const composing = ref(false);
let lastSubInputValue = context.value.subInput?.value ?? "";
watch(
  () => context.value.subInput?.value,
  (value) => {
    lastSubInputValue = value ?? "";
  },
);
function action(id: string): void {
  controller?.action(id);
  emit("action", id);
}
function navigateSubInput(event: KeyboardEvent, direction: "up" | "down" | "left" | "right"): void {
  if (!controller?.navigate || composing.value || event.isComposing) return;
  const input = event.target as HTMLInputElement;
  if (direction === "left" || direction === "right") {
    const start = input.selectionStart ?? 0;
    const end = input.selectionEnd ?? 0;
    if (start !== end) return;
    if (direction === "left" ? start > 0 : end < input.value.length) return;
  }
  event.preventDefault();
  controller.navigate(direction);
}
function forwardHeaderKey(event: KeyboardEvent): void {
  if (!controller?.keydown) return;
  const input = event.currentTarget as HTMLInputElement;
  const payload: HeaderKeyEvent = {
    key: event.key,
    code: event.code,
    altKey: event.altKey,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    shiftKey: event.shiftKey,
    repeat: event.repeat,
    isComposing: event.isComposing || composing.value || event.keyCode === 229,
    defaultPrevented: event.defaultPrevented,
    keyCode: event.keyCode,
    value: input.value,
    selectionStart: input.selectionStart,
    selectionEnd: input.selectionEnd,
  };
  controller.keydown(payload);
}
function changeSubInput(event: Event, submit = false): void {
  if (
    composing.value ||
    (event as KeyboardEvent).isComposing ||
    (event as KeyboardEvent).keyCode === 229
  )
    return;
  const value = (event.target as HTMLInputElement).value;
  if (submit) {
    event.preventDefault();
    if ((event as KeyboardEvent).repeat) return;
  } else if (lastSubInputValue === value) return;
  lastSubInputValue = value;
  controller?.subInput(value, submit);
  emit("subInput", value, submit);
}

const { t } = useI18n();
const searchInput = ref<HTMLInputElement | null>(null);
const maximized = ref(false);
let unlistenResize: UnlistenFn | undefined;
let disposed = false;
onMounted(async () => {
  if (detached.value) {
    const window = getCurrentWindow();
    const syncMaximized = async (): Promise<void> => {
      maximized.value = await window.isMaximized().catch(() => false);
    };
    unlistenResize = await window.onResized(syncMaximized).catch(() => undefined);
    if (disposed) {
      unlistenResize?.();
      return;
    }
    await syncMaximized();
  }
});

onBeforeUnmount(() => {
  disposed = true;
  unlistenResize?.();
});

function focusSearch(): void {
  if (context.value.subInput) {
    searchInput.value?.focus();
  }
}

/** 把 DOM 当前值当作一次普通的 subinput 变更提交（复用 changeSubInput 的 IME/去重规则）。 */
function commitSubInput(input: HTMLInputElement): void {
  changeSubInput({ target: input } as unknown as Event);
}

/** 窗口级字符按键的落点：聚焦搜索框、追加文本、光标移到末尾并触发变更。 */
function insertText(text: string): void {
  const input = searchInput.value;
  if (!context.value.subInput || !input) return;
  input.focus();
  input.value = `${input.value}${text}`;
  input.setSelectionRange(input.value.length, input.value.length);
  commitSubInput(input);
}

/** 窗口级删除按键：聚焦搜索框，删除选区或末尾一个字符并触发变更。 */
function deleteBackward(): void {
  const input = searchInput.value;
  if (!context.value.subInput || !input) return;
  input.focus();
  const start = input.selectionStart ?? input.value.length;
  const end = input.selectionEnd ?? input.value.length;
  if (start !== end) {
    input.value = `${input.value.slice(0, start)}${input.value.slice(end)}`;
    input.setSelectionRange(start, start);
  } else if (start > 0) {
    input.value = `${input.value.slice(0, start - 1)}${input.value.slice(start)}`;
    input.setSelectionRange(start - 1, start - 1);
  } else {
    return;
  }
  commitSubInput(input);
}

/**
 * Header 空白区按下左键时聚焦搜索框；按钮、链接与输入控件保留自身行为。
 *
 * 使用 mousedown 而不是 click：Header 是 Tauri 拖拽区，拖拽路径会吞掉 mouseup/click，
 * 只有非拖拽的点击才可能冒出 click。
 *
 * 聚焦后 preventDefault：非拖拽子元素（标题、胶囊、窗口按钮容器等）命中本处理器后，
 * Chromium 还会执行默认的鼠标聚焦步骤，把焦点移到 body，撤销刚设置的搜索框焦点。
 * Tauri 2.12.5 的 drag.js 不检查 defaultPrevented，因此阻止默认行为不影响窗口拖拽。
 */
function onHeaderMousedown(event: MouseEvent): void {
  if (event.button !== 0) return;
  const target = event.target instanceof Element ? event.target : null;
  if (
    target?.closest(
      'input,textarea,select,button,a,[contenteditable]:not([contenteditable="false"])',
    )
  )
    return;
  event.preventDefault();
  focusSearch();
}

defineExpose({ focusSearch, insertText, deleteBackward });
</script>

<template>
  <header
    class="bg-background/95 flex h-[var(--header-height)] min-w-0 shrink-0 items-center gap-2 overflow-hidden border-b border-border-subtle px-3"
    :style="headerStyle"
    data-tauri-drag-region
    @mousedown="onHeaderMousedown"
  >
    <div
      v-if="detached && chrome === 'host' && isMac"
      class="sol-window-controls flex shrink-0 items-center gap-1 pr-1"
    >
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md hover:bg-destructive/15 hover:text-destructive"
        :aria-label="t('window.close')"
        @click="action('window:close')"
      >
        <X class="size-4" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md"
        :aria-label="t('window.minimize')"
        @click="action('window:minimize')"
      >
        <Minus class="size-4" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md"
        :aria-label="t(maximized ? 'window.restore' : 'window.maximize')"
        @click="action('window:maximize')"
      >
        <component :is="maximized ? Minimize : Maximize" class="size-4" aria-hidden="true" />
      </button>
    </div>

    <div v-if="detached" class="flex min-w-0 items-center gap-2 px-0.5">
      <EntityIcon
        :kind="iconUrl ? 'asset' : 'host'"
        :src="iconUrl ?? undefined"
        :size="18"
        :alt="title"
        :dev="context.development"
      />
      <span class="max-w-40 truncate text-[13.5px] font-semibold tracking-[-0.01em]" :title="title">
        {{ title }}
      </span>
      <span
        v-if="contextLabel"
        class="text-xs text-muted-foreground/45 select-none"
        aria-hidden="true"
        >/</span
      >
      <span
        v-if="contextLabel"
        class="max-w-32 truncate text-xs text-muted-foreground"
        :title="contextLabel"
        >{{ contextLabel }}</span
      >
    </div>
    <div
      v-else
      class="flex h-9 min-w-0 max-w-[60%] items-stretch overflow-hidden rounded-full border border-border bg-background shadow-[var(--shadow-xs)]"
    >
      <div
        class="flex min-w-0 items-center gap-2 bg-accent pl-3 text-accent-foreground"
        :class="contextLabel ? 'sol-header-name pr-5' : 'pr-1.5'"
      >
        <EntityIcon
          :kind="iconUrl ? 'asset' : 'host'"
          :src="iconUrl ?? undefined"
          :size="20"
          :alt="title"
          :dev="context.development"
        />
        <span class="max-w-40 truncate text-sm font-semibold" :title="title">{{ title }}</span>
        <button
          v-if="!contextLabel"
          type="button"
          class="sol-icon-button size-6 shrink-0 rounded-full"
          :aria-label="t('header.closeContext')"
          @click="action('back')"
        >
          <X class="size-3.5" aria-hidden="true" />
        </button>
      </div>
      <div
        v-if="contextLabel"
        class="relative -ml-[9px] flex min-w-0 items-center justify-center pl-5 pr-9"
      >
        <span
          v-if="contextLabel"
          class="max-w-32 truncate text-center text-sm text-muted-foreground"
          :title="contextLabel"
          >{{ contextLabel }}</span
        >
        <button
          type="button"
          class="sol-icon-button size-6 shrink-0 rounded-full"
          :class="{ 'absolute right-1.5 top-1/2 -translate-y-1/2': contextLabel }"
          :aria-label="t('header.closeContext')"
          @click="action('back')"
        >
          <X class="size-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>

    <div class="min-w-0 flex-1" data-slot="header-input">
      <input
        v-if="context.subInput"
        ref="searchInput"
        :value="context.subInput.value"
        @input="changeSubInput"
        @compositionstart="composing = true"
        @compositionend="
          composing = false;
          changeSubInput($event);
        "
        @keydown.enter="changeSubInput($event, true)"
        @keydown.up="navigateSubInput($event, 'up')"
        @keydown.down="navigateSubInput($event, 'down')"
        @keydown.left="navigateSubInput($event, 'left')"
        @keydown.right="navigateSubInput($event, 'right')"
        @keydown="forwardHeaderKey"
        type="text"
        class="sol-header-search h-9 w-full rounded-md px-1 text-sm outline-none placeholder:text-muted-foreground/70"
        :placeholder="context.subInput.placeholder"
        :aria-label="context.subInput.placeholder"
        spellcheck="false"
        autocomplete="off"
      />
    </div>

    <button
      v-for="item in context.actions"
      :key="item.id"
      type="button"
      class="sol-icon-button size-7 shrink-0 rounded-md"
      :class="
        item.id === 'pin' && context.alwaysOnTop
          ? 'border-border bg-accent text-accent-foreground hover:bg-accent hover:text-accent-foreground'
          : ''
      "
      :aria-label="item.label"
      :title="item.label"
      @click="action(item.id)"
    >
      <component :is="icons[item.icon]" class="size-4" aria-hidden="true" />
    </button>

    <div
      v-if="detached && chrome === 'host' && !isMac"
      class="sol-window-controls flex shrink-0 items-center gap-0.5 pl-1"
    >
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md"
        :aria-label="t('window.minimize')"
        @click="action('window:minimize')"
      >
        <Minus class="size-4" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md"
        :aria-label="t(maximized ? 'window.restore' : 'window.maximize')"
        @click="action('window:maximize')"
      >
        <component :is="maximized ? Minimize : Maximize" class="size-4" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="sol-icon-button size-7 shrink-0 rounded-md hover:bg-destructive/15 hover:text-destructive"
        :aria-label="t('window.close')"
        @click="action('window:close')"
      >
        <X class="size-4" aria-hidden="true" />
      </button>
    </div>
  </header>
</template>
