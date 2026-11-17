<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import {
  PhCheck as Check,
  PhCaretRight as ChevronRight,
  PhEyeSlash as EyeOff,
  PhSignOut as LogOut,
  PhExport,
  PhDownloadSimple,
  PhGearSix as Settings,
} from "@phosphor-icons/vue";
import type { HeaderMenuItem, HeaderMenuSetup } from "@/lib/header-menu";

const { setup } = defineProps<{ setup: HeaderMenuSetup }>();
const root = ref<HTMLElement>();
const expanded = ref(false);
const busy = ref(false);
const error = ref("");
const icons: Record<string, unknown> = {
  separate: PhExport,
  attach: PhDownloadSimple,
  "plugin-manage": Settings,
  behavior: Settings,
  hide: EyeOff,
  close: LogOut,
};
let observer: ResizeObserver | undefined;
let height = 0;

async function command(action: string, size?: number): Promise<void> {
  try {
    await invoke("plugin_menu", { action, height: size });
  } catch (cause) {
    error.value = (cause as { message?: string }).message ?? String(cause);
  }
}
async function choose(item: HeaderMenuItem): Promise<void> {
  if (busy.value || !item.enabled) return;
  if (item.children) {
    expanded.value = !expanded.value;
    return;
  }
  busy.value = true;
  await command(item.id!);
  busy.value = false;
}
async function keydown(event: KeyboardEvent): Promise<void> {
  if (event.isComposing) return;
  if (
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "d" &&
    !event.repeat
  ) {
    const item = setup.items.find((item) => item.id === "separate" || item.id === "attach");
    if (item) {
      event.preventDefault();
      await choose(item);
    }
    return;
  }
  if (event.key === "Escape" || event.key === "Tab") {
    event.preventDefault();
    await command("dismiss");
    return;
  }
  if (event.key === "ArrowLeft" && expanded.value) {
    event.preventDefault();
    expanded.value = false;
    await nextTick();
    root.value?.querySelector<HTMLButtonElement>("[aria-expanded]")?.focus();
    return;
  }
  if (event.key === "ArrowRight" && (event.target as HTMLElement).hasAttribute("aria-expanded")) {
    event.preventDefault();
    expanded.value = true;
    await nextTick();
    root.value
      ?.querySelector<HTMLButtonElement>('[role="menuitemcheckbox"]:not(:disabled)')
      ?.focus();
    return;
  }
  if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  const buttons = [...root.value!.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
  const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
  const next =
    event.key === "Home"
      ? 0
      : event.key === "End"
        ? buttons.length - 1
        : (index + (event.key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
  buttons[next]?.focus();
}
onMounted(async () => {
  height = Math.ceil(root.value!.getBoundingClientRect().height);
  await command("ready", height);
  root.value?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  observer = new ResizeObserver(() => {
    const next = Math.ceil(root.value!.getBoundingClientRect().height);
    if (height === next) return;
    height = next;
    void command("resize", height);
  });
  observer.observe(root.value!);
});
onBeforeUnmount(() => observer?.disconnect());
</script>

<template>
  <div
    ref="root"
    role="menu"
    :aria-label="setup.english ? 'More' : '更多'"
    class="rounded-lg border border-border bg-popover p-1 text-popover-foreground"
    @keydown="keydown"
  >
    <template v-for="(item, index) in setup.items" :key="item.id ?? index">
      <div v-if="item.separator" role="separator" class="my-1 h-px bg-border" />
      <template v-else>
        <button
          type="button"
          role="menuitem"
          :aria-label="item.label"
          :disabled="!item.enabled || busy"
          :aria-expanded="item.children ? expanded : undefined"
          :aria-haspopup="item.children ? 'menu' : undefined"
          class="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-sm outline-none hover:bg-accent focus:bg-accent disabled:opacity-40"
          @click="choose(item)"
        >
          <component
            :is="icons[item.id ?? '']"
            class="size-3.5 shrink-0 text-muted-foreground"
            aria-hidden="true"
          />
          <span class="flex-1">{{ item.label }}</span>
          <ChevronRight
            v-if="item.children"
            class="size-3.5"
            :class="{ 'rotate-90': expanded }"
            aria-hidden="true"
          />
          <span v-else-if="item.shortcut" class="text-xs text-muted-foreground">{{
            item.shortcut
          }}</span>
        </button>
        <div
          v-if="item.children && expanded"
          role="menu"
          :aria-label="item.label"
          class="ml-3 border-l border-border pl-1"
        >
          <button
            v-for="child in item.children"
            :key="child.id"
            type="button"
            role="menuitemcheckbox"
            :aria-checked="child.checked"
            :disabled="!child.enabled || busy"
            class="flex min-h-8 w-full items-center gap-2 rounded-sm px-2 py-1 text-left text-xs outline-none hover:bg-accent focus:bg-accent disabled:opacity-40"
            @click="choose(child)"
          >
            <span class="size-3.5 shrink-0"
              ><Check v-if="child.checked" class="size-3.5" aria-hidden="true"
            /></span>
            {{ child.label }}
          </button>
        </div>
      </template>
    </template>
    <p v-if="error" role="alert" class="px-2 py-1 text-xs text-destructive">{{ error }}</p>
  </div>
</template>
