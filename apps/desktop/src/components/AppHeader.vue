<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  EyeOff,
  Info,
  LogOut,
  MoreHorizontal,
  PanelRightOpen,
  Pin,
  PinOff,
  RotateCcw,
  X,
} from "@lucide/vue";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@sol/ui";
import { useHeaderContext, type HeaderContext } from "@/lib/header-context";
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";
import { host } from "@/lib/host";
import windowControls from "@/assets/window-controls.svg?no-inline";

const props = defineProps<{ context?: HeaderContext }>();
const emit = defineEmits<{ action: [id: string]; subInput: [value: string, submit: boolean] }>();
const controller = useHeaderContext();
const context = computed(() => props.context ?? controller!.context.value);
const detached = computed(() => context.value.presentation === "detached");
const name = computed(() => context.value.name);
const iconUrl = computed(() => context.value.iconUrl);
const contextLabel = computed(() => context.value.contextLabel);
const menuGroups = computed(() =>
  ["window", "context", "app"]
    .map((group) => ({
      group,
      actions: context.value.actions.filter((action) => action.group === group),
    }))
    .filter((group) => group.actions.length > 0),
);
const icons: Record<string, unknown> = {
  hide: EyeOff,
  about: Info,
  quit: LogOut,
  separate: PanelRightOpen,
  reload: RotateCcw,
  close: X,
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
const moreOpen = ref(false);
const searchInput = ref<HTMLInputElement | null>(null);
const capsule = ref<HTMLElement | null>(null);
const leftSegment = ref<HTMLElement | null>(null);
const rightMinWidth = ref(0);
const maximized = ref(false);
const pinned = ref(false);
const pinBusy = ref(true);
let unlistenResize: UnlistenFn | undefined;
let disposed = false;
let leftObserver: ResizeObserver | null = null;
let capsuleObserver: ResizeObserver | null = null;

function syncCapsuleWidths(): void {
  const width = leftSegment.value?.getBoundingClientRect().width ?? 0;
  if (width > 0) {
    rightMinWidth.value = Math.ceil(width);
  }
}

watch([name, contextLabel], () => void nextTick(syncCapsuleWidths), { deep: true });

onMounted(async () => {
  leftObserver = new ResizeObserver(syncCapsuleWidths);
  capsuleObserver = new ResizeObserver(syncCapsuleWidths);
  if (leftSegment.value) {
    leftObserver.observe(leftSegment.value);
  }
  if (capsule.value) {
    capsuleObserver.observe(capsule.value);
  }
  syncCapsuleWidths();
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
    pinned.value = await window.isAlwaysOnTop().catch(() => false);
    pinBusy.value = false;
  }
});

function setMoreOpen(open: boolean): void {
  moreOpen.value = open;
}

watch(moreOpen, (open) => {
  void host.windowSetBlurSuppressed(open).catch(() => undefined);
});

onBeforeUnmount(() => {
  disposed = true;
  unlistenResize?.();
  leftObserver?.disconnect();
  leftObserver = null;
  capsuleObserver?.disconnect();
  capsuleObserver = null;
  void host.windowSetBlurSuppressed(false).catch(() => undefined);
});

function focusSearch(): void {
  if (context.value.subInput) {
    searchInput.value?.focus();
  }
}

function togglePinned(): void {
  if (pinBusy.value) {
    return;
  }
  const next = !pinned.value;
  pinBusy.value = true;
  void getCurrentWindow()
    .setAlwaysOnTop(next)
    .then(() => {
      pinned.value = next;
    })
    .catch(() => undefined)
    .finally(() => {
      pinBusy.value = false;
    });
}

defineExpose({ focusSearch });
</script>

<template>
  <header
    class="bg-card flex h-[var(--header-height)] min-w-0 shrink-0 items-center gap-2 overflow-hidden border-b-[1px] border-border px-3"
    data-tauri-drag-region
  >
    <div v-if="detached" class="flex min-w-0 items-center gap-2 px-1">
      <EntityIcon
        :kind="iconUrl ? 'asset' : 'host'"
        :src="iconUrl ?? undefined"
        :size="20"
        :alt="name"
      />
      <span class="max-w-40 truncate text-[15px] font-semibold" :title="name">{{ name }}</span>
      <span
        v-if="contextLabel"
        class="max-w-32 truncate text-xs text-muted-foreground"
        :title="contextLabel"
        >{{ contextLabel }}</span
      >
    </div>
    <div
      v-else
      ref="capsule"
      class="flex h-9 min-w-0 max-w-[60%] items-stretch overflow-hidden rounded-full border border-border bg-background"
    >
      <div ref="leftSegment" class="sol-header-name flex min-w-0 items-center gap-2 pl-3 pr-5">
        <EntityIcon
          :kind="iconUrl ? 'asset' : 'host'"
          :src="iconUrl ?? undefined"
          :size="20"
          :alt="name"
        />
        <span class="max-w-40 truncate text-[15px] font-semibold tracking-tight" :title="name">{{
          name
        }}</span>
      </div>
      <div
        class="flex min-w-0 shrink-0 items-stretch pr-1"
        :style="contextLabel && rightMinWidth > 0 ? { minWidth: `${rightMinWidth}px` } : undefined"
      >
        <span
          v-if="contextLabel"
          class="max-w-32 self-center truncate px-2 text-xs text-muted-foreground"
          :title="contextLabel"
          >{{ contextLabel }}</span
        >
        <button
          type="button"
          class="sol-icon-button size-6 shrink-0 self-center rounded-full"
          :aria-label="t('header.closeContext')"
          @click="action('back')"
        >
          <X class="size-3.5" />
        </button>
      </div>
    </div>

    <div v-if="context.subInput" class="min-w-0 flex-1">
      <input
        ref="searchInput"
        :value="context.subInput.value"
        @input="changeSubInput"
        @compositionstart="composing = true"
        @compositionend="
          composing = false;
          changeSubInput($event);
        "
        @keydown.enter="changeSubInput($event, true)"
        type="text"
        class="sol-header-search h-9 w-full rounded-md px-1 text-xs outline-none placeholder:text-muted-foreground"
        :placeholder="context.subInput.placeholder"
        :aria-label="context.subInput.placeholder"
        spellcheck="false"
        autocomplete="off"
      />
    </div>

    <button
      v-if="detached"
      type="button"
      class="sol-icon-button size-7 shrink-0 rounded-md"
      :class="{ 'bg-accent text-accent-foreground': pinned }"
      :aria-label="t(pinned ? 'window.unpin' : 'window.pin')"
      :title="t(pinned ? 'window.unpin' : 'window.pin')"
      :aria-pressed="pinned"
      :disabled="pinBusy"
      @click="togglePinned"
    >
      <component :is="pinned ? PinOff : Pin" class="size-4" aria-hidden="true" />
    </button>

    <DropdownMenu v-model:open="moreOpen" @update:open="setMoreOpen">
      <DropdownMenuTrigger as-child>
        <button
          type="button"
          class="sol-icon-button size-7 shrink-0 rounded-md"
          :aria-label="t('more.menu')"
        >
          <MoreHorizontal class="size-4" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" class="w-48 p-1">
        <template v-for="(group, index) in menuGroups" :key="group.group">
          <DropdownMenuSeparator v-if="index > 0" />
          <DropdownMenuLabel class="px-2 py-1 text-[11px] text-muted-foreground">{{
            t("more.group" + group.group.charAt(0).toUpperCase() + group.group.slice(1))
          }}</DropdownMenuLabel>
          <DropdownMenuItem
            v-for="item in group.actions"
            :key="item.id"
            class="gap-2 text-sm"
            @select="action(item.id)"
          >
            <component
              :is="icons[item.icon ?? '']"
              v-if="item.icon && icons[item.icon]"
              class="size-3.5 text-muted-foreground"
              aria-hidden="true"
            />
            {{ item.label }}
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenu>

    <div v-if="detached" class="sol-window-controls flex shrink-0 items-center gap-1.5 pl-1">
      <button
        type="button"
        class="sol-traffic-light bg-[#28c840]"
        :aria-label="t(maximized ? 'window.restore' : 'window.maximize')"
        @click="action('window:maximize')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#${maximized ? 'restore' : 'maximize'}`" />
        </svg>
      </button>
      <button
        type="button"
        class="sol-traffic-light bg-[#febc2e]"
        :aria-label="t('window.minimize')"
        @click="action('window:minimize')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#minimize`" />
        </svg>
      </button>
      <button
        type="button"
        class="sol-traffic-light bg-[#ff5f57]"
        :aria-label="t('window.close')"
        @click="action('window:close')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#close`" />
        </svg>
      </button>
    </div>
  </header>
</template>
