<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { PluginSessionInfo } from "@sol/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import AppHeader from "@/components/AppHeader.vue";
import { asHostError, host, listenHost } from "@/lib/host";
import { registerHeaderContext, type HeaderContext } from "@/lib/header-context";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{ session: PluginSessionInfo }>();
const state = ref(props.session);
const content = ref<HTMLElement | null>(null);
const error = ref("");
const { t } = useI18n();
let observer: ResizeObserver | undefined;
const unlisteners: UnlistenFn[] = [];
let disposed = false;
const context = computed<HeaderContext>(() => ({
  name: state.value.name,
  iconUrl: state.value.iconUrl,
  presentation: ["detached", "settings"].includes(state.value.presentation)
    ? "detached"
    : "embedded",
  subInput: state.value.subInput,
  actions: [
    ...(state.value.detachable && state.value.presentation === "embedded"
      ? [{ id: "separate", label: t("more.separate"), icon: "separate" }]
      : []),
    ...(state.value.attachable
      ? [{ id: "attach", label: t("header.attach"), icon: "attach" }]
      : []),
  ],
}));
async function action(id: string): Promise<void> {
  try {
    if (id === "window:minimize") await getCurrentWindow().minimize();
    else if (id === "window:maximize") await getCurrentWindow().toggleMaximize();
    else
      await host.pluginControl(
        state.value.sessionId,
        id === "separate" ? "detach" : ["back", "window:close"].includes(id) ? "close" : id,
      );
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}
function onKeydown(event: KeyboardEvent): void {
  if (
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    !event.defaultPrevented &&
    event.key.toLowerCase() === "d" &&
    !event.isComposing &&
    !event.repeat
  ) {
    event.preventDefault();
    if (state.value.attachable) void action("attach");
    else if (state.value.detachable && state.value.presentation === "embedded")
      void action("detach");
    return;
  }
  if (
    event.key !== "Escape" ||
    event.isComposing ||
    event.keyCode === 229 ||
    event.defaultPrevented ||
    event.repeat
  )
    return;
  if (
    document.querySelector(
      '[data-slot="dropdown-menu-content"],[data-slot="dialog-content"],[data-slot="alert-dialog-content"],[data-slot="select-content"]',
    )
  )
    return;
  if (state.value.escapeEnabled === false) return;
  event.preventDefault();
  void action("escape");
}
registerHeaderContext({
  context,
  action: (id) => {
    void action(id);
  },
  subInput: (value, submit) => {
    void host.pluginControl(state.value.sessionId, "sub-input", {
      value,
      event: submit ? "submit" : "change",
    });
  },
});
async function syncBounds(): Promise<void> {
  if (disposed || !content.value) return;
  const bounds = content.value.getBoundingClientRect();
  const frame = content.value.parentElement!.getBoundingClientRect();
  if (!bounds.width || !bounds.height) return;
  const overlay = state.value.presentation === "overlay";
  const topInset = overlay ? 2 : 0;
  const bottomInset = 2;
  try {
    await host.pluginBounds(state.value.sessionId, {
      x: frame.x + 2,
      y: bounds.y + topInset,
      width: frame.width - 4,
      height: bounds.height - topInset - bottomInset,
    });
  } catch (cause) {
    if (!disposed) error.value = asHostError(cause).message;
  }
}
onMounted(async () => {
  try {
    state.value = await host.pluginSession(props.session.sessionId);
    if (disposed) return;
    unlisteners.push(
      await listenHost<{ sessionId: string; action: string }>("plugin:menu", (next) => {
        if (next.sessionId === state.value.sessionId) void action(next.action);
      }),
      await listenHost<{ sessionId: string; message: string }>("plugin:error", (next) => {
        if (next.sessionId === state.value.sessionId) error.value = next.message;
      }),
      await listenHost<PluginSessionInfo>("plugin:header", (next) => {
        if (next.sessionId === state.value.sessionId) {
          state.value = next;
          void nextTick(syncBounds);
        }
      }),
    );
    if (disposed) {
      for (const unlisten of unlisteners) unlisten();
      return;
    }
    state.value = await host.pluginSession(props.session.sessionId);
    if (state.value.presentation === "embedded" && props.session.presentation === "embedded") {
      await host.pluginControl(state.value.sessionId, "visibility", true);
      await host.windowSetSize(720, 500);
    }
    observer = new ResizeObserver(() => {
      void syncBounds();
    });
    if (content.value) observer.observe(content.value);
    await nextTick();
    await syncBounds();
    document.addEventListener("keydown", onKeydown);
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
});
onBeforeUnmount(() => {
  disposed = true;
  document.removeEventListener("keydown", onKeydown);
  if (state.value.presentation === "embedded") {
    void host.pluginControl(state.value.sessionId, "visibility", false).catch(() => {});
  }
  observer?.disconnect();
  for (const unlisten of unlisteners) unlisten();
});
</script>

<template>
  <section
    class="relative flex h-full flex-col overflow-hidden rounded-xl bg-background"
    style="--header-height: 56px"
  >
    <AppHeader v-if="state.presentation !== 'overlay'" />
    <div ref="content" data-slot="plugin-content" class="min-h-0 flex-1" />
    <p v-if="error" role="alert" class="border-t border-border px-3 py-2 text-sm text-destructive">
      {{ error }}
    </p>
    <div
      class="pointer-events-none absolute inset-px z-20 rounded-[11px] border border-border"
      aria-hidden="true"
    />
  </section>
</template>
