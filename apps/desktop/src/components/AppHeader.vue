<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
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
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";
import { host } from "@/lib/host";
import windowControls from "@/assets/window-controls.svg?no-inline";

const props = withDefaults(
  defineProps<{
    detached?: boolean;
    name: string;
    nameTitle?: string;
    contextLabel?: string;
    nativeMenu?: boolean;
    searchPlaceholder?: string;
    showSearch?: boolean;
    tabs?: Array<{ id: string; label: string }>;
    activeTab?: string;
    appActions?: boolean;
    canSeparate?: boolean;
    detachedCloseMode?: "attach" | "close";
    detachedCloseLabel?: string;
    iconUrl?: string | null;
    surface?: "card" | "background";
  }>(),
  {
    detached: false,
    searchPlaceholder: "",
    showSearch: true,
    tabs: () => [],
    activeTab: "",
    appActions: true,
    canSeparate: true,
    detachedCloseMode: "attach",
    detachedCloseLabel: "",
    iconUrl: null,
    surface: "card",
  },
);

const emit = defineEmits<{
  back: [];
  separate: [];
  attach: [];
  close: [];
  hide: [];
  reload: [];
  tab: [id: string];
  about: [];
  "window-action": [action: "close" | "minimize" | "maximize"];
  "menu-open": [open: boolean];
  menu: [anchor: { x: number; y: number }];
}>();

const search = defineModel<string>("search", { default: "" });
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

watch([() => props.name, () => props.tabs], () => void nextTick(syncCapsuleWidths), { deep: true });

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
  if (props.detached) {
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

function showNativeMenu(event: MouseEvent): void {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
  emit("menu", { x: rect.left, y: rect.bottom });
}

watch(moreOpen, (open) => {
  emit("menu-open", open);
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
  if (props.showSearch) {
    searchInput.value?.focus();
  }
}

function quit(): void {
  void host.appQuit().catch(() => undefined);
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
    class="flex h-[var(--header-height)] min-w-0 shrink-0 items-center gap-2 overflow-hidden border-b-[1px] border-border px-3"
    :class="surface === 'background' ? 'bg-background' : 'bg-card'"
    data-tauri-drag-region="deep"
  >
    <div v-if="detached" class="flex min-w-0 items-center gap-2 px-1">
      <EntityIcon
        :kind="iconUrl ? 'plugin' : 'host'"
        :src="iconUrl ?? undefined"
        :size="20"
        :alt="name"
      />
      <span class="max-w-40 truncate text-sm font-medium" :title="nameTitle ?? name">{{
        name
      }}</span>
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
          :kind="iconUrl ? 'plugin' : 'host'"
          :src="iconUrl ?? undefined"
          :size="20"
          :alt="name"
        />
        <span
          class="max-w-40 truncate text-[15px] font-semibold tracking-tight"
          :title="nameTitle ?? name"
          >{{ name }}</span
        >
      </div>
      <div
        class="flex min-w-0 shrink-0 items-stretch pr-1"
        :style="tabs.length ? { minWidth: `${rightMinWidth}px` } : undefined"
      >
        <span
          v-if="contextLabel"
          class="max-w-32 self-center truncate px-2 text-xs text-muted-foreground"
          :title="contextLabel"
          >{{ contextLabel }}</span
        >
        <button
          v-for="tab in tabs"
          :key="tab.id"
          type="button"
          class="flex flex-1 items-center justify-center gap-1 px-2.5 text-sm transition-colors"
          :class="
            tab.id === activeTab
              ? 'font-medium text-foreground'
              : 'text-muted-foreground hover:bg-hover-background hover:text-foreground'
          "
          :aria-current="tab.id === activeTab ? 'page' : undefined"
          @click="tab.id !== activeTab && emit('tab', tab.id)"
        >
          {{ tab.label }}
        </button>
        <button
          type="button"
          class="sol-icon-button size-6 shrink-0 self-center rounded-full"
          :aria-label="t('header.closeContext')"
          @click="emit('back')"
        >
          <X class="size-3.5" />
        </button>
      </div>
    </div>

    <div v-if="showSearch" class="min-w-0 flex-1">
      <input
        ref="searchInput"
        v-model="search"
        type="text"
        class="sol-header-search h-9 w-full rounded-md px-1 text-sm outline-none placeholder:text-muted-foreground"
        :placeholder="searchPlaceholder"
        :aria-label="searchPlaceholder"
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

    <button
      v-if="nativeMenu"
      type="button"
      class="sol-icon-button size-7 shrink-0 rounded-md"
      :aria-label="t('more.menu')"
      @click="showNativeMenu"
    >
      <MoreHorizontal class="size-4" />
    </button>
    <DropdownMenu v-else v-model:open="moreOpen" @update:open="setMoreOpen">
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
        <DropdownMenuLabel class="px-2 py-1 text-[11px] text-muted-foreground">
          {{ t("more.groupWindow") }}
        </DropdownMenuLabel>
        <template v-if="detached">
          <DropdownMenuItem class="gap-2 text-sm" @select="emit('reload')">
            <RotateCcw class="size-3.5 text-muted-foreground" aria-hidden="true" />
            {{ t("more.reload") }}
          </DropdownMenuItem>
          <DropdownMenuItem
            class="gap-2 text-sm"
            @select="detachedCloseMode === 'close' ? emit('close') : emit('attach')"
          >
            <X class="size-3.5 text-muted-foreground" aria-hidden="true" />
            {{ detachedCloseLabel || t("more.close") }}
          </DropdownMenuItem>
        </template>
        <template v-else>
          <DropdownMenuItem v-if="canSeparate" class="gap-2 text-sm" @select="emit('separate')">
            <PanelRightOpen class="size-3.5 text-muted-foreground" aria-hidden="true" />
            {{ t("more.separate") }}
          </DropdownMenuItem>
          <DropdownMenuItem class="gap-2 text-sm" @select="emit('hide')">
            <EyeOff class="size-3.5 text-muted-foreground" aria-hidden="true" />
            {{ t("more.hide") }}
          </DropdownMenuItem>
        </template>
        <DropdownMenuSeparator v-if="appActions" />
        <DropdownMenuLabel v-if="appActions" class="px-2 py-1 text-[11px] text-muted-foreground">
          {{ t("more.groupApp") }}
        </DropdownMenuLabel>
        <DropdownMenuItem v-if="appActions" class="gap-2 text-sm" @select="emit('about')">
          <Info class="size-3.5 text-muted-foreground" aria-hidden="true" />
          {{ t("more.about") }}
        </DropdownMenuItem>
        <DropdownMenuItem v-if="appActions" class="gap-2 text-sm" @select="quit">
          <LogOut class="size-3.5 text-muted-foreground" aria-hidden="true" />
          {{ t("more.quit") }}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>

    <div v-if="detached" class="sol-window-controls flex shrink-0 items-center gap-1.5 pl-1">
      <button
        type="button"
        class="sol-traffic-light bg-[#28c840]"
        :aria-label="t(maximized ? 'window.restore' : 'window.maximize')"
        @click="emit('window-action', 'maximize')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#${maximized ? 'restore' : 'maximize'}`" />
        </svg>
      </button>
      <button
        type="button"
        class="sol-traffic-light bg-[#febc2e]"
        :aria-label="t('window.minimize')"
        @click="emit('window-action', 'minimize')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#minimize`" />
        </svg>
      </button>
      <button
        type="button"
        class="sol-traffic-light bg-[#ff5f57]"
        :aria-label="t('window.close')"
        @click="emit('window-action', 'close')"
      >
        <svg class="size-3" viewBox="0 0 85.4 85.4" aria-hidden="true">
          <use :href="`${windowControls}#close`" />
        </svg>
      </button>
    </div>
  </header>
</template>
