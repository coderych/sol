<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { sol, type DynamicCommand, type KeyActivityEvent, type MouseActivityEvent } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { supported, pluginId, busy, sharedState, runStep, invocationOptions } = useLabRuntime();

const suggestionTitle = ref("自定义搜索建议条目");
const dynamicCode = ref("sdk-bookmark");
const dynamicName = ref("SDK 动态书签");
const dynamicCommands = ref<DynamicCommand[]>([]);

const scheduleCode = ref("sdk-ping");
const scheduleCron = ref("* * * * *");
const scheduleDescription = ref("每分钟向 SDK 实验室推送一次心跳事件，便于演示验证");
const inputText = ref("Hello from Sol Input!");

const addSuggestion = () => {
  if (!suggestionTitle.value.trim()) return;
  sharedState.searchSuggestions.push({
    id: `custom-${Date.now()}`,
    title: suggestionTitle.value.trim(),
    subtitle: "来自 automation-lab 实时添加",
  });
};

const upsertDynamic = () =>
  runStep("commands.upsertDynamic", "注册动态指令", async () => {
    const created = await sol.commands.upsertDynamic(
      {
        code: dynamicCode.value,
        name: dynamicName.value,
        presentation: "detached",
        matches: [{ type: "keyword", value: dynamicCode.value, mode: "prefix" }],
      },
      invocationOptions(),
    );
    dynamicCommands.value = await sol.commands.listDynamic();
    return created;
  });

const listDynamic = () =>
  runStep("commands.listDynamic", "列出动态指令", async () => {
    const list = await sol.commands.listDynamic();
    dynamicCommands.value = list;
    return list;
  });

const removeDynamic = () =>
  runStep("commands.removeDynamic", "移除动态指令", async () => {
    const removed = await sol.commands.removeDynamic(dynamicCode.value, invocationOptions());
    dynamicCommands.value = await sol.commands.listDynamic();
    return { removed };
  });

const readShortcut = () =>
  runStep("commands.getShortcut", "读取指令快捷键", () =>
    sol.commands.getShortcut(`${pluginId()}:demo`),
  );

const openShortcutSettings = () =>
  runStep("commands.openShortcutSettings", "打开快捷键设置页", () =>
    sol.commands.openShortcutSettings(`${pluginId()}:demo`, invocationOptions()),
  );

const formatTime = (ms?: number | null): string => {
  if (!ms) return "—";
  return new Date(ms).toLocaleString();
};

const createSchedule = () =>
  runStep("schedule.request", "注册 Cron 定时任务", async () => {
    const task = await sol.schedule.request(
      {
        code: scheduleCode.value,
        label: "SDK Demo 周期心跳",
        description: scheduleDescription.value,
        trigger: { kind: "cron", cron: scheduleCron.value },
      },
      invocationOptions(),
    );
    sharedState.schedules = await sol.schedule.list();
    return task;
  });

const createQuickOnceSchedule = () =>
  runStep("schedule.request", "注册 15 秒后一次性任务", async () => {
    const at = Date.now() + 15_000;
    const task = await sol.schedule.request(
      {
        code: `${scheduleCode.value}-once`,
        label: "SDK Demo 15秒验证任务",
        description: "一次性演示任务：注册后约 15 秒触发并推送 schedule.onTrigger",
        trigger: { kind: "once", at },
      },
      invocationOptions(),
    );
    sharedState.schedules = await sol.schedule.list();
    return task;
  });

const listSchedules = () =>
  runStep("schedule.list", "列出定时任务", async () => {
    const list = await sol.schedule.list();
    sharedState.schedules = list;
    return list;
  });

const removeSchedule = () =>
  runStep("schedule.remove", "移除定时任务", async () => {
    const removed = await sol.schedule.remove(scheduleCode.value, invocationOptions());
    sharedState.schedules = await sol.schedule.list();
    return { removed };
  });

const simulateTypeText = () =>
  runStep("input.typeText", "模拟键入文本", () =>
    sol.input.typeText(inputText.value, invocationOptions()),
  );
const simulatePressKey = () =>
  runStep("input.pressKey", "模拟按键", () =>
    sol.input.pressKey("Return", [], invocationOptions()),
  );
const simulateMoveMouse = () =>
  runStep("input.moveMouse", "移动鼠标到 (200, 200)", () =>
    sol.input.moveMouse({ x: 200, y: 200 }, invocationOptions()),
  );
const simulateClickMouse = () =>
  runStep("input.clickMouse", "模拟左键单击", () =>
    sol.input.clickMouse(undefined, "left", false, invocationOptions()),
  );
const selectDragFiles = () =>
  runStep("files.select", "选择待拖拽文件", async () => {
    const items = await sol.files.select(
      { mode: "file", multiple: true, access: "read" },
      invocationOptions() ?? {},
    );
    if (items.length > 0) {
      sharedState.selectedPaths = items;
    }
    return items;
  });

const simulateStartDrag = () => {
  if (!sharedState.selectedPaths.length || busy.value) return;
  return runStep("input.startDrag", "触发原生文件拖拽起手", () =>
    sol.input.startDrag(
      sharedState.selectedPaths.map((p) => p.pathToken),
      invocationOptions(),
    ),
  );
};

const keyListening = ref(false);
const keyTotalCount = ref(0);
const lastKeyEvent = ref<KeyActivityEvent | null>(null);
const keyHistory = ref<KeyActivityEvent[]>([]);
let unsubscribeKeyActivity: (() => void) | null = null;

const startKeyListener = () =>
  runStep("input.startKeyListener", "开启全局键盘活动监听", async () => {
    if (!unsubscribeKeyActivity) {
      unsubscribeKeyActivity = sol.input.onKeyActivity((event) => {
        keyTotalCount.value += 1;
        lastKeyEvent.value = event;
        keyHistory.value = [event, ...keyHistory.value.slice(0, 15)];
      });
    }
    await sol.input.startKeyListener(invocationOptions());
    keyListening.value = true;
    return { listening: true };
  });

const stopKeyListener = () =>
  runStep("input.stopKeyListener", "停止全局键盘活动监听", async () => {
    await sol.input.stopKeyListener(invocationOptions());
    unsubscribeKeyActivity?.();
    unsubscribeKeyActivity = null;
    keyListening.value = false;
    return { listening: false, totalReceived: keyTotalCount.value };
  });

const clearKeyHistory = () => {
  keyTotalCount.value = 0;
  lastKeyEvent.value = null;
  keyHistory.value = [];
};

const mouseListening = ref(false);
const includeMouseMove = ref(false);
const mouseTotalCount = ref(0);
const lastMouseEvent = ref<MouseActivityEvent | null>(null);
const mouseHistory = ref<MouseActivityEvent[]>([]);
let unsubscribeMouseActivity: (() => void) | null = null;

const formatMouseEvent = (ev: MouseActivityEvent): string => {
  if (ev.kind === "down" || ev.kind === "up") {
    return `${ev.button ?? "?"} ${ev.kind} (${ev.x}, ${ev.y})`;
  }
  if (ev.kind === "wheel") {
    return `wheel dx=${ev.deltaX ?? 0} dy=${ev.deltaY ?? 0} (${ev.x}, ${ev.y})`;
  }
  return `move (${ev.x}, ${ev.y})`;
};

const startMouseListener = () =>
  runStep("input.startMouseListener", "开启全局鼠标活动监听", async () => {
    if (!unsubscribeMouseActivity) {
      unsubscribeMouseActivity = sol.input.onMouseActivity((event) => {
        mouseTotalCount.value += 1;
        lastMouseEvent.value = event;
        mouseHistory.value = [event, ...mouseHistory.value.slice(0, 15)];
      });
    }
    await sol.input.startMouseListener({
      includeMove: includeMouseMove.value,
      ...invocationOptions(),
    });
    mouseListening.value = true;
    return { listening: true, includeMove: includeMouseMove.value };
  });

const stopMouseListener = () =>
  runStep("input.stopMouseListener", "停止全局鼠标活动监听", async () => {
    await sol.input.stopMouseListener(invocationOptions());
    unsubscribeMouseActivity?.();
    unsubscribeMouseActivity = null;
    mouseListening.value = false;
    return { listening: false, totalReceived: mouseTotalCount.value };
  });

const clearMouseHistory = () => {
  mouseTotalCount.value = 0;
  lastMouseEvent.value = null;
  mouseHistory.value = [];
};

onBeforeUnmount(() => {
  unsubscribeKeyActivity?.();
  unsubscribeKeyActivity = null;
  if (keyListening.value) {
    keyListening.value = false;
    void sol.input.stopKeyListener().catch(() => {});
  }
  unsubscribeMouseActivity?.();
  unsubscribeMouseActivity = null;
  if (mouseListening.value) {
    mouseListening.value = false;
    void sol.input.stopMouseListener().catch(() => {});
  }
});
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">1. 主搜索框动态建议 (search.onProvide)</h2>
      <p class="mb-2 text-xs text-muted-foreground">
        已注册 <code class="font-mono">sol.search.onProvide</code> 监听。在主搜索栏输入
        <code class="font-mono">自动化</code> 或
        <code class="font-mono">sdk-auto</code>，宿主会实时拉取下方建议列表：
      </p>
      <div class="mb-2 flex items-center gap-2">
        <Input v-model="suggestionTitle" class="h-8 text-xs" placeholder="新增一条建议标题" />
        <Button size="sm" @click="addSuggestion">添加建议项</Button>
      </div>
      <div class="flex flex-wrap gap-1.5 text-xs">
        <span
          v-for="item in sharedState.searchSuggestions"
          :key="item.id"
          class="rounded border border-border bg-background px-2 py-0.5"
        >
          {{ item.title }}
        </span>
      </div>
    </div>

    <div class="grid grid-cols-1 gap-4 @lg/demo:grid-cols-2">
      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">2. 动态指令与快捷键 (commands.*)</h2>
        <div class="mb-2 flex items-center gap-2">
          <Input v-model="dynamicCode" class="h-8 text-xs" placeholder="指令 code" />
          <Input v-model="dynamicName" class="h-8 text-xs" placeholder="指令名称" />
        </div>
        <div class="mb-2 flex flex-wrap gap-1.5">
          <Button size="sm" :disabled="!!busy" @click="upsertDynamic">注册动态指令</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="listDynamic">列表</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="removeDynamic"
            >移除</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="readShortcut">
            查快捷键
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="openShortcutSettings">
            打开快捷键设置
          </Button>
        </div>
        <div v-if="dynamicCommands.length" class="text-xs text-muted-foreground">
          已注册：{{ dynamicCommands.map((c) => `${c.name}(${c.code})`).join("、") }}
        </div>
      </div>

      <div class="rounded-lg border border-border bg-card p-3">
        <div class="mb-2 flex items-center justify-between gap-2">
          <h2 class="text-sm font-semibold">3. 定时任务调度 (schedule.*)</h2>
          <span
            class="rounded-full px-2 py-0.5 text-[11px] font-medium"
            :class="
              sharedState.scheduleTriggerCount > 0
                ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                : 'bg-muted text-muted-foreground'
            "
          >
            已触发：{{ sharedState.scheduleTriggerCount }} 次
          </span>
        </div>
        <div class="mb-2 grid grid-cols-1 gap-2 @sm/demo:grid-cols-2">
          <Input v-model="scheduleCode" class="h-8 text-xs" placeholder="任务 code" />
          <Input v-model="scheduleCron" class="h-8 font-mono text-xs" placeholder="Cron 表达式" />
        </div>
        <Input
          v-model="scheduleDescription"
          class="mb-2 h-8 text-xs"
          placeholder="任务说明（将展示在宿主设置中）"
        />
        <div class="mb-2 flex flex-wrap gap-1.5">
          <Button size="sm" :disabled="!!busy" @click="createQuickOnceSchedule">
            15 秒后触发（快速验证）
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="createSchedule">
            注册 Cron 任务
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="listSchedules">
            列表
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="removeSchedule">
            移除
          </Button>
        </div>
        <div
          v-if="sharedState.lastScheduleTrigger"
          class="mb-2 rounded border border-emerald-500/30 bg-emerald-500/10 px-2 py-1 text-[11px] text-emerald-700 dark:text-emerald-300"
        >
          最近触发：<code class="font-mono">{{ sharedState.lastScheduleTrigger.code }}</code> @
          {{ formatTime(sharedState.lastScheduleTrigger.triggeredAt) }}
        </div>
        <div v-if="sharedState.schedules.length" class="space-y-1.5 text-xs">
          <div
            v-for="task in sharedState.schedules"
            :key="task.code"
            class="rounded border border-border bg-background px-2 py-1.5"
          >
            <div class="flex items-center justify-between gap-2">
              <span class="font-medium">{{ task.label }} ({{ task.code }})</span>
              <span class="rounded bg-muted px-1.5 py-0.5 text-[10px] font-mono">
                {{ task.status ?? "active" }}
              </span>
            </div>
            <div v-if="task.description" class="mt-0.5 text-[11px] text-muted-foreground">
              {{ task.description }}
            </div>
            <div class="mt-0.5 flex flex-wrap gap-x-3 text-[11px] text-muted-foreground">
              <span>
                规则：{{
                  task.trigger.kind === "once"
                    ? `一次性 (${formatTime(task.trigger.at)})`
                    : task.trigger.cron
                }}
              </span>
              <span>下次运行：{{ formatTime(task.nextRunAt) }}</span>
              <span v-if="task.runCount !== undefined">累计运行：{{ task.runCount }} 次</span>
            </div>
          </div>
        </div>
      </div>
    </div>

    <div v-if="supported.has('input:simulate')" class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">输入模拟 (input.*)</h2>
      <p class="mb-2 text-xs text-muted-foreground">选择文件后，按住下方手柄将文件拖到其他应用。</p>
      <div class="flex flex-wrap items-center gap-2">
        <Input v-model="inputText" class="h-8 w-52 text-xs" placeholder="模拟键入文本" />
        <Button size="sm" variant="outline" :disabled="!!busy" @click="simulateTypeText">
          typeText
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="simulatePressKey">
          pressKey(Enter)
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="simulateMoveMouse">
          moveMouse
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="simulateClickMouse">
          clickMouse
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="selectDragFiles">
          选择待拖拽文件
        </Button>
        <Button
          size="sm"
          variant="secondary"
          :disabled="!!busy || sharedState.selectedPaths.length === 0"
          class="cursor-grab select-none active:cursor-grabbing"
          @mousedown.prevent="simulateStartDrag"
        >
          按住拖出 ({{ sharedState.selectedPaths.length }})
        </Button>
      </div>
    </div>

    <div v-if="supported.has('input:listen')" class="rounded-lg border border-border bg-card p-3">
      <div class="mb-2 flex items-center justify-between gap-2">
        <h2 class="text-sm font-semibold">
          全局键鼠活动监听 (input.startKeyListener / startMouseListener)
        </h2>
        <div class="flex items-center gap-1.5">
          <span
            class="rounded-full px-2 py-0.5 text-[11px] font-medium"
            :class="
              keyListening
                ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                : 'bg-muted text-muted-foreground'
            "
          >
            键盘：{{ keyListening ? "监听中" : "未启动" }}
          </span>
          <span
            class="rounded-full px-2 py-0.5 text-[11px] font-medium"
            :class="
              mouseListening
                ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                : 'bg-muted text-muted-foreground'
            "
          >
            鼠标：{{ mouseListening ? "监听中" : "未启动" }}
          </span>
        </div>
      </div>
      <p class="mb-2 text-xs text-muted-foreground">
        需声明 <code class="font-mono">input:listen</code> 权限（支持 Windows / macOS；macOS
        需授输入监控权限）。建议先点击右上角「分离窗口」再切到普通应用测试；注：Windows UIPI
        会阻止低权限进程监听以管理员权限运行的窗口。
      </p>
      <div class="mb-3 flex flex-wrap items-center gap-2">
        <Button size="sm" :disabled="!!busy || keyListening" @click="startKeyListener">
          startKeyListener
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !keyListening"
          @click="stopKeyListener"
        >
          stopKeyListener
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="keyTotalCount === 0"
          @click="clearKeyHistory"
        >
          清空键盘
        </Button>
        <span class="text-xs text-muted-foreground">键盘：{{ keyTotalCount }} 次</span>
      </div>

      <div
        v-if="lastKeyEvent"
        class="mb-2 flex flex-wrap items-center gap-2 rounded-md border border-border bg-background px-2.5 py-1.5 text-xs"
      >
        <span class="text-muted-foreground">最新按键：</span>
        <code class="rounded bg-muted px-1.5 py-0.5 font-mono font-semibold">{{
          lastKeyEvent.key
        }}</code>
        <span class="font-mono text-muted-foreground">vk={{ lastKeyEvent.vk }}</span>
        <span
          v-if="lastKeyEvent.combo"
          class="rounded bg-primary/15 px-1.5 py-0.5 font-mono font-medium text-primary"
        >
          {{ lastKeyEvent.combo }}
        </span>
        <span v-if="lastKeyEvent.modifiers.length" class="text-muted-foreground">
          修饰键：{{ lastKeyEvent.modifiers.join(" + ") }}
        </span>
      </div>

      <div v-if="keyHistory.length" class="mb-3 flex flex-wrap gap-1.5 text-xs">
        <span
          v-for="(item, idx) in keyHistory"
          :key="`${item.timestamp}-${idx}`"
          class="rounded border border-border bg-background px-2 py-0.5 font-mono"
        >
          {{ item.combo ?? item.key }}
        </span>
      </div>

      <div class="mb-2 flex flex-wrap items-center gap-2 border-t border-border pt-2.5">
        <Button size="sm" :disabled="!!busy || mouseListening" @click="startMouseListener">
          startMouseListener
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !mouseListening"
          @click="stopMouseListener"
        >
          stopMouseListener
        </Button>
        <label class="flex cursor-pointer items-center gap-1 text-xs text-muted-foreground">
          <input
            v-model="includeMouseMove"
            type="checkbox"
            :disabled="mouseListening"
            class="accent-primary"
          />
          包含移动（节流 50ms）
        </label>
        <Button
          size="sm"
          variant="outline"
          :disabled="mouseTotalCount === 0"
          @click="clearMouseHistory"
        >
          清空鼠标
        </Button>
        <span class="text-xs text-muted-foreground">鼠标：{{ mouseTotalCount }} 次</span>
      </div>

      <div
        v-if="lastMouseEvent"
        class="mb-2 flex flex-wrap items-center gap-2 rounded-md border border-border bg-background px-2.5 py-1.5 text-xs"
      >
        <span class="text-muted-foreground">最新鼠标：</span>
        <code class="rounded bg-muted px-1.5 py-0.5 font-mono font-semibold">{{
          formatMouseEvent(lastMouseEvent)
        }}</code>
      </div>

      <div v-if="mouseHistory.length" class="flex flex-wrap gap-1.5 text-xs">
        <span
          v-for="(item, idx) in mouseHistory"
          :key="`${item.timestamp}-${idx}`"
          class="rounded border border-border bg-background px-2 py-0.5 font-mono"
        >
          {{ formatMouseEvent(item) }}
        </span>
      </div>
    </div>
  </div>
</template>
