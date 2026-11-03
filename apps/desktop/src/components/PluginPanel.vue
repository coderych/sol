<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { PluginSessionInfo } from "@sol/core";
import AppHeader from "@/components/AppHeader.vue";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";

const props = defineProps<{
  session: PluginSessionInfo;
  detached: boolean;
  active: boolean;
  shell?: boolean;
}>();

const emit = defineEmits<{ close: [] }>();

const { t } = useI18n();
const header = ref<InstanceType<typeof AppHeader> | null>(null);
const content = ref<HTMLElement | null>(null);
const subInput = ref("");
const error = ref<string | null>(null);
const menuBusy = ref(false);
let disposed = false;
let boundsPending = false;
let boundsTask: Promise<void> | null = null;
let observer: ResizeObserver | null = null;
let sizeTimer: ReturnType<typeof setTimeout> | undefined;

const options = computed(() => props.session.subInput);
const showSubInput = computed(() => options.value !== null);

watch(
  options,
  (next) => {
    subInput.value = next?.value ?? "";
    void nextTick(() => header.value?.focusSearch());
  },
  { immediate: true },
);

watch(subInput, (value) => {
  if (!showSubInput.value) {
    return;
  }
  void host.pluginsSubInput(props.session.sessionId, value, "change").catch(() => undefined);
});

function submitSubInput(): void {
  if (!showSubInput.value) {
    return;
  }
  void host
    .pluginsSubInput(props.session.sessionId, subInput.value, "submit")
    .catch(() => undefined);
}

function syncBounds(): Promise<void> {
  boundsPending = true;
  if (!boundsTask) {
    boundsTask = (async () => {
      while (boundsPending && !disposed) {
        boundsPending = false;
        await applyBounds();
      }
    })().finally(() => {
      boundsTask = null;
    });
  }
  return boundsTask;
}

async function applyBounds(): Promise<void> {
  if (!props.active || (!props.shell && props.session.detached)) {
    return;
  }
  const element = content.value;
  if (!element) {
    return;
  }
  const rect = element.getBoundingClientRect();
  if (rect.width < 1 || rect.height < 1) {
    return;
  }
  const viewportWidth = window.innerWidth;
  const viewportHeight = window.innerHeight;
  const left = Math.max(0, Math.ceil(rect.left));
  const top = Math.max(0, Math.ceil(rect.top));
  const width = Math.min(viewportWidth - left, Math.floor(rect.left + rect.width) - left);
  const height = Math.min(viewportHeight - top, Math.floor(rect.top + rect.height) - top);
  if (width < 1 || height < 1) return;
  const surface = element.parentElement!;
  const style = getComputedStyle(surface);
  const radius = Math.max(
    0,
    (parseFloat(style.borderBottomLeftRadius) || 0) - (parseFloat(style.borderLeftWidth) || 0),
  );
  await host
    .pluginsSetPanelBounds(props.session.sessionId, left, top, width, height, radius)
    .catch((cause) => {
      error.value = asHostError(cause).message;
    });
}

async function showMenu(anchor: { x: number; y: number }): Promise<void> {
  if (menuBusy.value) return;
  menuBusy.value = true;
  try {
    await host.pluginsShowMenu(props.session.sessionId, anchor.x, anchor.y);
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    menuBusy.value = false;
  }
}

function observe(): void {
  observer?.disconnect();
  if (!content.value || (!props.shell && props.session.detached)) {
    return;
  }
  observer = new ResizeObserver(() => void syncBounds());
  observer.observe(content.value);
  void syncBounds();
}

function applyWindowSize(): void {
  clearTimeout(sizeTimer);
  if (!props.active || props.detached) {
    return;
  }
  void host.windowSetSize(720, 560).catch(() => undefined);
  // 搜索面板的 ResizeObserver 可能在切换瞬间后到，延迟再确认一次插件面板尺寸。
  sizeTimer = setTimeout(() => {
    if (props.active && !props.detached) {
      void host.windowSetSize(720, 560).catch(() => undefined);
    }
  }, 160);
}

async function closeSession(): Promise<void> {
  try {
    await host.pluginsCloseView(props.session.sessionId);
  } catch {
    // 会话可能已随窗口销毁。
  }
  emit("close");
}

async function reloadView(): Promise<void> {
  error.value = null;
  try {
    await host.pluginsReloadView(props.session.sessionId);
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

async function detach(): Promise<void> {
  error.value = null;
  try {
    await host.pluginsDetachView(props.session.sessionId);
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

async function attach(): Promise<void> {
  error.value = null;
  try {
    await host.pluginsAttachView(props.session.sessionId);
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

function windowAction(action: "close" | "minimize" | "maximize"): void {
  if (action === "close") {
    void closeSession();
    return;
  }
  void host.pluginShellControl(action).catch((cause) => {
    error.value = asHostError(cause).message;
  });
}

watch(
  () => [props.detached, props.active, options.value?.value],
  async () => {
    await nextTick();
    if (props.active && (props.shell || !props.session.detached)) {
      applyWindowSize();
      await nextTick();
      observe();
    }
  },
);

function onKeydown(event: KeyboardEvent): void {
  if (!props.active || event.key !== "Escape" || event.isComposing) {
    return;
  }
  event.preventDefault();
  event.stopImmediatePropagation();
  if (!menuBusy.value) void closeSession();
}

onMounted(async () => {
  document.addEventListener("keydown", onKeydown, true);
  if (props.active && (props.shell || !props.session.detached)) {
    applyWindowSize();
    await nextTick();
  }
  observe();
});

onBeforeUnmount(() => {
  disposed = true;
  document.removeEventListener("keydown", onKeydown, true);
  clearTimeout(sizeTimer);
  observer?.disconnect();
  observer = null;
});
</script>

<template>
  <div class="flex h-full min-w-0 w-full flex-col overflow-hidden p-px">
    <section
      class="sol-surface flex min-h-0 min-w-0 w-full flex-1 flex-col overflow-hidden rounded-xl"
    >
      <AppHeader
        ref="header"
        v-model:search="subInput"
        :detached="detached"
        :name="session.name"
        :context-label="detached ? undefined : session.commandName"
        :icon-url="session.iconUrl"
        :show-search="showSubInput"
        :search-placeholder="options?.placeholder ?? t('plugin.subInput')"
        :app-actions="false"
        native-menu
        :can-separate="session.detachable"
        :detached-close-mode="shell ? 'close' : 'attach'"
        :detached-close-label="shell ? t('plugin.closeAndReturn') : ''"
        surface="background"
        @back="closeSession"
        @close="closeSession"
        @separate="detach"
        @attach="attach"
        @hide="host.windowHide()"
        @about="host.pluginsOpenSettings(session.pluginId)"
        @reload="reloadView"
        @window-action="windowAction"
        @menu="showMenu"
        @keydown.enter.prevent="submitSubInput"
      />
      <p v-if="error" class="border-b-[0.5px] border-border px-3 py-2 text-xs text-destructive">
        {{ error }}
      </p>
      <div ref="content" class="min-h-0 min-w-0 w-full flex-1 overflow-hidden bg-background" />
    </section>
  </div>
</template>

<style scoped>
.sol-surface {
  --surface-border-width: 1px;
}
</style>
