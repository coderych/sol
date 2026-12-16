<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { sol, type InvocationContext, type PluginWindowState, type Unsubscribe } from "@sol/sdk";

const props = defineProps<{
  /** 首次进入的调用上下文，由 App.vue 路由层传入（本视图挂载晚于首次 onEnter）。 */
  initialContext: InvocationContext | null;
}>();

// 迟到的 onEnter 订阅不会重放当前调用，首次上下文只能由路由层下发；
// 之后的重复进入仍由本视图自行订阅更新。
const context = shallowRef<InvocationContext | null>(props.initialContext);
const state = ref<PluginWindowState | null>(null);
const error = ref("");
const win = sol.window;
let unsubscribers: Unsubscribe[] = [];

const title = computed(() => {
  if (state.value?.title) return state.value.title;
  return context.value?.commandCode === "window-float" ? "悬浮卡片" : "SDK 窗口组合";
});
const customHeader = computed(() => state.value?.header === "none");
const showCustomHeader = computed(
  () => state.value?.header === "none" && state.value?.chrome === "host",
);
const pinned = computed(() => state.value?.alwaysOnTop ?? false);
const maximized = computed(() => state.value?.maximized ?? false);
const fullscreen = computed(() => state.value?.fullscreen ?? false);
const safeLeft = computed(() => state.value?.insets?.left ?? 0);
const contentStyle = computed(() => {
  if (!state.value || state.value.header !== "none" || state.value.chrome !== "system") {
    return undefined;
  }
  return {
    paddingTop: `${state.value.insets?.top ?? 0}px`,
    paddingLeft: `${state.value.insets?.left ?? 0}px`,
  };
});
const summary = computed(() =>
  state.value
    ? `${state.value.chrome} chrome  ${state.value.header} header  ${Math.round(state.value.bounds.width)}×${Math.round(state.value.bounds.height)}`
    : "读取窗口状态",
);

async function run(action: () => Promise<unknown>): Promise<void> {
  try {
    error.value = "";
    await action();
    state.value = await win.getState();
  } catch (cause) {
    error.value = String(cause);
  }
}

function drag(event: PointerEvent): void {
  if ((event.target as HTMLElement).closest("button")) return;
  void win.startDragging().catch(() => {});
}

function beginDrag(event: PointerEvent): void {
  event.preventDefault();
  void win.startDragging().catch(() => {});
}

onMounted(async () => {
  unsubscribers = [
    sol.lifecycle.onEnter((next) => {
      context.value = next;
    }),
    win.onStateChange((next) => {
      state.value = next;
    }),
  ];
  // ready 握手由入口 App完成；本视图因首次 onEnter 才挂载，
  // 到达这里时握手必然已结束，直接读取窗口状态即可。
  try {
    state.value = await win.getState();
  } catch (cause) {
    error.value = String(cause);
  }
});

onBeforeUnmount(() => {
  for (const unsubscribe of unsubscribers) unsubscribe();
});
</script>

<template>
  <div
    class="flex h-full min-h-0 flex-col text-foreground"
    :class="state?.transparent ? 'bg-transparent' : 'bg-background'"
    :style="contentStyle"
  >
    <header
      v-if="showCustomHeader"
      class="flex h-11 shrink-0 items-center gap-2 border-b border-border bg-card px-3 select-none"
      :style="{ paddingLeft: `${Math.max(12, safeLeft + 8)}px` }"
      data-sol-drag-region
      @pointerdown="drag"
    >
      <span class="min-w-0 flex-1 truncate text-sm font-semibold">{{ title }}</span>
      <button
        type="button"
        class="rounded px-2 py-1 text-xs text-muted-foreground hover:bg-muted"
        @pointerdown.stop
        @click="run(() => win.minimize())"
      >
        最小化
      </button>
      <button
        type="button"
        class="rounded px-2 py-1 text-xs text-muted-foreground hover:bg-muted"
        @pointerdown.stop
        @click="run(() => win.setAlwaysOnTop(!pinned))"
      >
        {{ pinned ? "取消固定" : "固定" }}
      </button>
      <button
        type="button"
        class="rounded px-2 py-1 text-xs text-muted-foreground hover:bg-muted"
        @pointerdown.stop
        @click="run(() => win.setHeader({ visible: true }))"
      >
        宿主 Header
      </button>
      <button
        type="button"
        class="rounded px-2 py-1 text-xs text-destructive hover:bg-muted"
        @pointerdown.stop
        @click="run(() => win.close())"
      >
        关闭
      </button>
    </header>

    <main class="min-h-0 flex-1 overflow-auto p-5">
      <div class="mx-auto flex max-w-xl flex-col gap-4">
        <div>
          <h1 class="text-lg font-semibold">{{ title }}</h1>
          <p class="mt-1 text-xs text-muted-foreground">
            {{ context?.commandCode || "window" }} {{ summary }}
          </p>
        </div>

        <div class="rounded-lg border border-border bg-card p-3 text-xs">
          <pre class="whitespace-pre-wrap break-all">{{ JSON.stringify(state, null, 2) }}</pre>
        </div>

        <div class="flex flex-wrap gap-2">
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.minimize())"
          >
            最小化
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => (maximized ? win.unmaximize() : win.maximize()))"
          >
            {{ maximized ? "还原" : "最大化" }}
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setFullscreen(!fullscreen))"
          >
            {{ fullscreen ? "退出全屏" : "全屏" }}
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setAlwaysOnTop(!pinned))"
          >
            {{ pinned ? "取消置顶" : "置顶" }}
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @pointerdown="beginDrag"
          >
            按住拖动窗口
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setResizable(!(state?.resizable ?? true)))"
          >
            {{ state?.resizable ? "禁用缩放" : "启用缩放" }}
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setTitle('窗口标题已更新'))"
          >
            修改标题
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="
              run(() =>
                customHeader ? win.setHeader({ visible: true }) : win.setHeader({ visible: false }),
              )
            "
          >
            {{ customHeader ? "显示宿主 Header" : "隐藏宿主 Header" }}
          </button>
          <button
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setBounds({ x: 40, y: 40, width: 520, height: 360 }))"
          >
            移动到 (40, 40)
          </button>
          <button
            v-if="state?.header === 'none' && state?.chrome === 'none'"
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="run(() => win.setTransparent(!(state?.transparent ?? false)))"
          >
            {{ state?.transparent ? "取消透明" : "设为透明" }}
          </button>
          <button
            v-if="state?.presentation === 'detached'"
            class="rounded border border-border px-3 py-1.5 text-xs hover:bg-muted"
            @click="
              run(() =>
                win.setIgnoreCursorEvents(!(state?.ignoreCursorEvents ?? false), { forward: true }),
              )
            "
          >
            {{ state?.ignoreCursorEvents ? "关闭穿透" : "鼠标穿透" }}
          </button>
          <button
            class="rounded border border-destructive/40 px-3 py-1.5 text-xs text-destructive hover:bg-muted"
            @click="run(() => win.close())"
          >
            关闭
          </button>
        </div>

        <p
          v-if="error"
          role="alert"
          class="rounded border border-destructive/30 p-3 text-xs text-destructive"
        >
          {{ error }}
        </p>

        <p class="text-xs leading-relaxed text-muted-foreground">
          Header 由宿主渲染时使用宿主窗口按钮；Header 为 none 时由本页绘制标题栏。系统按钮来自
          chrome: system，窗口控制全部经过 SDK 桥。
        </p>
      </div>
    </main>
  </div>
</template>
