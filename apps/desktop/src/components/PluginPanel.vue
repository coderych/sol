<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { DefaultActionEvent, HeaderKeyEvent, PluginSessionInfo } from "@sol/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import AppHeader from "@/components/AppHeader.vue";
import { asHostError, host, listenHost } from "@/lib/host";
import { registerHeaderContext, type HeaderContext } from "@/lib/header-context";
import {
  handlePluginPanelKey,
  type PluginPanelKeyHandlers,
  type PluginPanelKeyEventLike,
} from "@/lib/plugin-panel-keyboard";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{ session: PluginSessionInfo }>();
const state = ref(props.session);
const content = ref<HTMLElement | null>(null);
const header = ref<InstanceType<typeof AppHeader> | null>(null);
const { t } = useI18n();
let observer: ResizeObserver | undefined;
let syncTimer: ReturnType<typeof setTimeout> | undefined;
let secondSyncTimer: ReturnType<typeof setTimeout> | undefined;
const unlisteners: UnlistenFn[] = [];
let disposed = false;
let lastError = "";
let lastErrorAt = 0;
function reportError(cause: unknown): void {
  const message = cause instanceof Error ? cause.message : String(cause);
  const now = Date.now();
  if (!message || (message === lastError && now - lastErrorAt < 2000)) return;
  lastError = message;
  lastErrorAt = now;
  void host.notifyError(message).catch(() => {});
}
const context = computed<HeaderContext>(() => ({
  name: state.value.name,
  iconUrl: state.value.iconUrl,
  title: state.value.title,
  alwaysOnTop: state.value.alwaysOnTop ?? false,
  presentation: ["detached", "settings"].includes(state.value.presentation)
    ? "detached"
    : "embedded",
  chrome: state.value.chrome ?? "host",
  safeAreaLeft: state.value.insets?.left ?? 0,
  development: state.value.development,
  subInput: state.value.subInput,
  actions: [
    ...(state.value.presentation === "detached"
      ? [
          {
            id: "pin",
            label: t(state.value.alwaysOnTop ? "header.unpin" : "header.pin"),
            icon: state.value.alwaysOnTop ? "unpin" : "pin",
          },
        ]
      : []),
    ...(state.value.detachable && state.value.presentation === "embedded"
      ? [{ id: "separate", label: t("more.separate"), icon: "separate" }]
      : []),
    ...(state.value.attachable
      ? [{ id: "attach", label: t("header.attach"), icon: "attach" }]
      : []),
    ...(state.value.settings && state.value.presentation !== "settings"
      ? [{ id: "plugin-settings", label: t("header.pluginSettings"), icon: "settings" }]
      : []),
  ],
}));
async function action(id: string): Promise<void> {
  try {
    if (id === "window:minimize") await host.pluginControl(state.value.sessionId, "minimize");
    else if (id === "window:maximize") await getCurrentWindow().toggleMaximize();
    else if (id === "pin")
      await host.pluginControl(state.value.sessionId, "pin", !state.value.alwaysOnTop);
    else if (id === "window:close" && state.value.presentation === "detached")
      // 分离窗口的关闭由宿主决定：启动器刚打开时返回并还原搜索，其余只收起窗口。
      await host.pluginControl(state.value.sessionId, "hide");
    else
      await host.pluginControl(
        state.value.sessionId,
        id === "separate" ? "detach" : id === "window:close" ? "close" : id,
      );
  } catch (cause) {
    reportError(asHostError(cause).message);
  }
}
/**
 * subinput 草稿：用户在本窗口敲下的最新值。
 * navigate/submit 一律带上它，避免插件尚未回传 `plugin:header` 时使用陈旧会话值。
 */
let subInputDraft = props.session.subInput?.value ?? "";
function syncDraft(): void {
  subInputDraft = state.value.subInput?.value ?? "";
}
function sendSubInput(payload: Record<string, unknown>): void {
  void host
    .pluginControl(state.value.sessionId, "sub-input", payload)
    .catch((cause) => reportError(asHostError(cause).message));
}
function focusHeaderIfAvailable(): void {
  const subInput = state.value.subInput;
  // 插件通过 setSubInput({ focus: true }) 明确请求内容区焦点时不再抢回 Header。
  if (!subInput || subInput.focus === true) return;
  void nextTick(() => header.value?.focusSearch());
}
defineExpose({ focusHeaderIfAvailable });

function defaultActionFor(
  event: Pick<HeaderKeyEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">,
): DefaultActionEvent["action"] | undefined {
  if (
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "d"
  ) {
    return "toggleDetached";
  }
  if (event.key === "Escape" && state.value.escapeEnabled !== false) return "escape";
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing || event.keyCode === 229 || event.defaultPrevented || event.repeat) return;
  const defaultAction = defaultActionFor(event);
  if (!defaultAction) return;
  if (
    defaultAction === "escape" &&
    document.querySelector(
      '[data-slot="dropdown-menu-content"],[data-slot="dialog-content"],[data-slot="alert-dialog-content"],[data-slot="select-content"]',
    )
  )
    return;
  event.preventDefault();
  void host
    .pluginControl(state.value.sessionId, "default-action", {
      action: defaultAction,
      source: "header",
    })
    .catch((cause) => reportError(asHostError(cause).message));
}

const keyHandlers: PluginPanelKeyHandlers = {
  // header 为 none 时不渲染 AppHeader（也就没有 subinput），字符/删除/提交不能成为死键。
  hasSubInput: () => Boolean(state.value.subInput) && state.value.header !== "none",
  draft: () => subInputDraft,
  navigate: (direction, value) => sendSubInput({ value, event: "navigate", direction }),
  submit: (value) => sendSubInput({ value, event: "submit" }),
  insertText: (text) => header.value?.insertText(text),
  deleteBackward: () => header.value?.deleteBackward(),
  focusSearch: () => header.value?.focusSearch(),
};
/** 窗口级按键：在捕获阶段把 Header 空白区/插件内容区的按键路由成语义动作。 */
function routePluginKey(event: KeyboardEvent): void {
  const payload: PluginPanelKeyEventLike = {
    key: event.key,
    keyCode: event.keyCode,
    isComposing: event.isComposing,
    defaultPrevented: event.defaultPrevented,
    repeat: event.repeat,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    altKey: event.altKey,
    shiftKey: event.shiftKey,
    target: event.target instanceof Element ? event.target : null,
    preventDefault: () => event.preventDefault(),
  };
  handlePluginPanelKey(payload, keyHandlers);
}

registerHeaderContext({
  context,
  action: (id) => {
    void action(id);
  },
  subInput: (value, submit) => {
    subInputDraft = value;
    if (state.value.subInput) state.value.subInput.value = value;
    sendSubInput({ value, event: submit ? "submit" : "change" });
  },
  navigate: (direction) => {
    sendSubInput({ value: subInputDraft, event: "navigate", direction });
  },
  keydown: (event) => {
    // 默认动作有独立的可取消事件，避免旧 keydown 回调把 ESC 转成 window.close。
    if (defaultActionFor(event)) return;
    void host.pluginControl(state.value.sessionId, "header-key", event).catch(() => {});
  },
});
function scheduleSync(): void {
  void nextTick(syncBounds);
  if (syncTimer) clearTimeout(syncTimer);
  if (secondSyncTimer) clearTimeout(secondSyncTimer);
  syncTimer = setTimeout(() => void syncBounds(), 80);
  secondSyncTimer = setTimeout(() => void syncBounds(), 240);
}
async function syncBounds(): Promise<void> {
  if (disposed || !content.value) return;
  const parent = content.value.parentElement;
  if (!parent) return;
  const bounds = content.value.getBoundingClientRect();
  const frame = parent.getBoundingClientRect();
  if (!bounds.width || !bounds.height) return;
  /** 插件页面贴齐宿主边框内缘，不留可见间距；Windows 原生 DWM 外框时内距为 0。 */
  const inset =
    state.value.chrome === "host" ? parseFloat(getComputedStyle(parent).borderLeftWidth) || 0 : 0;
  try {
    await host.pluginBounds(state.value.sessionId, {
      x: frame.x + inset,
      y: bounds.y,
      width: Math.max(1, frame.width - inset * 2),
      height: Math.max(1, bounds.height),
    });
  } catch (cause) {
    if (!disposed) reportError(asHostError(cause).message);
  }
}
/** 原生窗口改尺寸是异步生效的；等视口和内容区都达到目标尺寸并上报边界后再显示插件页面。 */
async function settleContent(height: number, timeout = 600): Promise<void> {
  const start = performance.now();
  while (!disposed && content.value) {
    // 插件可能在等待期间声明了新高度，以会话最新值为准。
    const target = state.value.height ?? height;
    const expected = Math.max(1, target - 60);
    const rect = content.value.getBoundingClientRect();
    const sized =
      Math.abs(window.innerHeight - target) <= 4 && rect.width > 0 && rect.height >= expected * 0.9;
    if (sized || performance.now() - start >= timeout) break;
    // 隐藏或后台 WebView 可能暂停 requestAnimationFrame；用定时器兜底，避免初始化悬停。
    await new Promise<void>((resolve) => {
      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        resolve();
      };
      const timer = setTimeout(finish, 16);
      requestAnimationFrame(() => {
        clearTimeout(timer);
        finish();
      });
    });
  }
  await syncBounds();
}
/** 宿主收到信号后才显示分离窗口；主窗口与嵌入页面无需等待，直接忽略。 */
function signalShellReady(): void {
  if (getCurrentWindow().label === "main") return;
  void host.pluginShellReady(state.value.sessionId).catch(() => {});
}
onMounted(async () => {
  document.addEventListener("keydown", onKeydown);
  document.addEventListener("keydown", routePluginKey, true);
  try {
    state.value = await host.pluginSession(props.session.sessionId);
    syncDraft();
    if (disposed) return;
    unlisteners.push(
      await listenHost<{ sessionId: string; message: string }>("plugin:error", (next) => {
        if (next.sessionId === state.value.sessionId) reportError(next.message);
      }),
      await listenHost<PluginSessionInfo>("plugin:header", (next) => {
        if (next.sessionId === state.value.sessionId) {
          state.value = next;
          lastError = "";
          // 宿主回传的 subInput.value 是权威值，覆盖本地草稿。
          syncDraft();
          scheduleSync();
        }
      }),
      await listenHost("plugin:focus-sub-input", () => {
        void nextTick(() => header.value?.focusSearch());
      }),
      await listenHost("window:shown", () => {
        focusHeaderIfAvailable();
      }),
      await listenHost<{ sessionId: string; width: number; height: number }>(
        "plugin:window-size",
        (next) => {
          if (next.sessionId !== state.value.sessionId) return;
          state.value.width = next.width;
          state.value.height = next.height;
          // 外壳的初始布局可能晚于插件的 ui.setWindowSize；收到声明后统一按新尺寸应用，
          // 避免清单默认高度把插件的动态高度覆盖回去。
          if (state.value.presentation === "embedded") {
            void host
              .windowSetSize(next.width, next.height, false, state.value.center === true)
              .catch(() => undefined);
          }
          // 窗口变高/变矮后，内容区与子 WebView 边界必须同步重报，否则插件视口
          // 仍停留在旧高度，列表下方会留出空白或内容被裁切。
          scheduleSync();
        },
      ),
    );
    if (disposed) {
      for (const unlisten of unlisteners) unlisten();
      return;
    }
    // Header 已按首次会话信息完成渲染，再通知宿主可以显示分离窗口。
    await nextTick();
    signalShellReady();
    state.value = await host.pluginSession(props.session.sessionId);
    if (disposed) return;
    syncDraft();
    if (state.value.presentation === "embedded" && props.session.presentation === "embedded") {
      const width = state.value.width ?? 720;
      const height = state.value.height ?? 500;
      await host.windowSetSize(width, height, false, state.value.center === true);
      if (disposed) return;
      await settleContent(height);
      if (disposed) return;
      await host.pluginControl(state.value.sessionId, "visibility", true);
      // WebView2 可能在隐藏时延迟应用边界，显示后补一次，确保首帧就是最终尺寸。
      await syncBounds();
    }
    observer = new ResizeObserver(() => {
      void syncBounds();
    });
    if (content.value) observer.observe(content.value);
    await nextTick();
    await syncBounds();
    scheduleSync();
    focusHeaderIfAvailable();
  } catch (cause) {
    reportError(asHostError(cause).message);
  }
});
onBeforeUnmount(() => {
  disposed = true;
  if (syncTimer) clearTimeout(syncTimer);
  if (secondSyncTimer) clearTimeout(secondSyncTimer);
  document.removeEventListener("keydown", onKeydown);
  document.removeEventListener("keydown", routePluginKey, true);
  observer?.disconnect();
  for (const unlisten of unlisteners) unlisten();
});
</script>

<template>
  <section
    class="relative flex h-full flex-col overflow-hidden"
    :class="[
      state.chrome === 'host' ? 'sol-surface sol-window-frame' : 'rounded-none',
      state.transparent ? 'bg-transparent' : 'bg-background',
    ]"
  >
    <AppHeader v-if="state.header !== 'none' && state.presentation !== 'overlay'" ref="header" />
    <div ref="content" data-slot="plugin-content" class="min-h-0 flex-1" />
  </section>
</template>
