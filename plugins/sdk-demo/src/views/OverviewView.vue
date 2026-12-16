<script setup lang="ts">
import { ref } from "vue";
import { sol, type ToastTone } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { ALL_PERMISSIONS, useLabRuntime } from "../composables/use-lab-runtime";

const emit = defineEmits<{ navigate: [route: string] }>();
const { context, pluginId, hostInfo, capabilities, busy, runStep, invocationOptions } =
  useLabRuntime();

const subInputText = ref("搜索能力或场景...");
const windowHeight = ref("560");
const toastTitle = ref("");
const toastMessage = ref("已复制到剪贴板");
const toastTone = ref<ToastTone>("success");
const toastDuration = ref("3500");
const confirmLabel = ref("继续执行");
const cancelLabel = ref("暂不");
const echoMessage = ref("Hello from SDK Call");
const osFeature = ref("clipboard:paste");

const scenarioCards = [
  {
    route: "files-lab",
    title: "文件、工作区与命令执行",
    desc: "files.* 授权读写/回收站、process.exec 二次确认、storage.file* 私有文件、workspace.*",
  },
  {
    route: "media-lab",
    title: "截图、取色、OCR 与录屏",
    desc: "screen.capture + pickColor 画布取色、多屏 DPI、scroll/record、assets.*、ocr、icons",
  },
  {
    route: "automation-lab",
    title: "搜索建议、动态指令与定时",
    desc: "search.onProvide、commands.*Dynamic/Shortcut、schedule.*、input.* 输入模拟",
  },
  {
    route: "clipboard-lab",
    title: "剪贴板与历史管理",
    desc: "clipboard.read/write*/paste* 多格式读写与回贴、clipboard.history.* 搜索/置顶/清理",
  },
  {
    route: "net-sys-lab",
    title: "网络、设置、系统与进程",
    desc: "http.request/stream、network.*、settings.*Secret、storage.*、process.*、system.*、log.*",
  },
  {
    route: "dev-lab",
    title: "插件开发工具链",
    desc: "developer.* 工程脚手架、开发预览、热重载、清单校验与打包",
  },
];

const loadHostInfo = () =>
  runStep("host.getInfo", "读取宿主信息", async () => {
    const info = await sol.host.getInfo();
    hostInfo.value = info;
    return info;
  });

const probeCapabilities = () =>
  runStep("host.getCapabilities", `探测全部 ${ALL_PERMISSIONS.length} 项宿主能力`, async () => {
    const list = await sol.host.getCapabilities([...ALL_PERMISSIONS]);
    capabilities.value = list;
    return list;
  });

const requestPermission = () =>
  runStep("host.requestOsPermission", "请求系统权限", () =>
    sol.host.requestOsPermission(osFeature.value),
  );

const applySubInput = () =>
  runStep("ui.setSubInput", "设置 Header 搜索框", () =>
    sol.ui.setSubInput({
      value: subInputText.value,
      placeholder: "输入测试文本并观察实时事件...",
      focusHeader: false,
    }),
  );

const clearSubInput = () =>
  runStep("ui.setSubInput", "隐藏 Header 搜索框", () => sol.ui.setSubInput(null));

const resizeWindow = () =>
  runStep("ui.setWindowSize", "调整窗口尺寸", () =>
    sol.ui.setWindowSize({ contentHeight: Number(windowHeight.value) || 520 }),
  );

const detachWindow = () => runStep("window.detach", "分离独立窗口", () => sol.window.detach());
const createWindow = () => runStep("window.create", "新建独立窗口", () => sol.window.create());

const showToast = (tone: ToastTone = toastTone.value) =>
  runStep("ui.toast", `弹出 ${tone} Toast`, () =>
    sol.ui.toast({
      title: toastTitle.value.trim() || undefined,
      message: toastMessage.value,
      tone,
      duration: Number(toastDuration.value) || undefined,
    }),
  );

const showLongToast = () =>
  runStep("ui.toast", "弹出超长自动换行 Toast", () =>
    sol.ui.toast({
      title: "长文本换行演示",
      message:
        "这是一段超过最大宽度的长提示文案，用于验证全局 Toast 浮层在超出 360px 时能够自然换行且保持窗口宽高贴合。",
      tone: "info",
    }),
  );

const showStackedToasts = () =>
  runStep("ui.toast", "连续弹出 3 条堆叠 Toast", async () => {
    await sol.ui.toast({ message: "第 1 条：普通提示", tone: "info" });
    await sol.ui.toast({ message: "第 2 条：警告提示", tone: "warning" });
    await sol.ui.toast({ title: "第 3 条", message: "保存成功", tone: "success" });
    return { count: 3 };
  });

const showConfirm = () =>
  runStep("ui.confirm", "弹出默认确认框", () =>
    sol.ui.confirm({
      title: "SDK 确认框演示",
      message: "验证自定义 confirmLabel 与 cancelLabel 按钮文案，支持回车快速确认。",
      tone: "default",
      confirmLabel: confirmLabel.value,
      cancelLabel: cancelLabel.value,
    }),
  );

const showDestructiveConfirm = () =>
  runStep("ui.confirm", "弹出危险操作确认框", () =>
    sol.ui.confirm({
      title: "删除项目「demo-plugin」？",
      message: "删除后将无法恢复，默认聚焦取消按钮，防止误按回车触发（Ctrl/Cmd+Enter 可确认）。",
      tone: "destructive",
      confirmLabel: "确认删除",
      cancelLabel: "取消",
    }),
  );

const showCodeConfirm = () =>
  runStep("ui.confirm", "弹出带代码预览的危险确认框", () =>
    sol.ui.confirm({
      title: "确认执行命令",
      message: "以下脚本将在当前工作区运行，请确认命令内容无误：",
      tone: "destructive",
      code: "pnpm --filter @sol/desktop build\nrm -rf ./dist/.cache/tmp-artifacts",
      confirmLabel: "执行命令",
      cancelLabel: "取消",
    }),
  );

const showSystemNotification = () =>
  runStep("notification.show", "发送 OS 系统原生通知", () => {
    const opts = invocationOptions();
    if (!opts) throw new Error("尚未收到宿主调用上下文");
    return sol.notification.show(
      {
        title: "Sol 系统通知演示",
        body: "此通知走操作系统原生通知中心，适合后台或定时任务提醒。",
      },
      opts,
    );
  });

const callEchoScript = () =>
  runStep("commands.call", "同步调用脚本指令 echo", () =>
    sol.commands.call(
      `${pluginId()}:echo`,
      { query: echoMessage.value, args: { message: echoMessage.value } },
      invocationOptions(),
    ),
  );

const openChildWindow = () =>
  runStep("commands.open", "打开子调用窗口 child", () =>
    sol.commands.open(`${pluginId()}:child`, { query: echoMessage.value }, invocationOptions()),
  );

const dispatchWindowHost = () =>
  runStep("commands.dispatch", "按关键词调度窗口示例", () =>
    sol.commands.dispatch(
      { keyword: "sdk-window-host", pluginId: pluginId() },
      { query: "from overview" },
      invocationOptions(),
    ),
  );
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <div class="mb-2 flex items-center justify-between">
        <h2 class="text-sm font-semibold">场景工作台导航</h2>
        <span class="text-xs text-muted-foreground">
          点击切换场景，或从启动器搜索 <code class="font-mono">sdk-*</code> 独立打开
        </span>
      </div>
      <div class="grid grid-cols-1 gap-2 @md/demo:grid-cols-2 @xl/demo:grid-cols-3">
        <button
          v-for="card in scenarioCards"
          :key="card.route"
          type="button"
          class="flex flex-col items-start rounded-md border border-border bg-background p-2.5 text-left transition-colors hover:bg-muted/60"
          @click="emit('navigate', card.route)"
        >
          <span class="text-xs font-semibold text-foreground">{{ card.title }}</span>
          <span class="mt-1 text-xs text-muted-foreground">{{ card.desc }}</span>
        </button>
      </div>
    </div>

    <div class="grid grid-cols-1 gap-4 @lg/demo:grid-cols-2">
      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">1. 宿主信息与能力矩阵 (host.*)</h2>
        <div class="mb-2 flex flex-wrap gap-2">
          <Button size="sm" :disabled="!!busy" @click="loadHostInfo">读取宿主信息</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="probeCapabilities">
            探测 {{ ALL_PERMISSIONS.length }} 项能力
          </Button>
        </div>
        <div class="mb-2 flex items-center gap-2">
          <Input v-model="osFeature" class="h-8 text-xs" placeholder="feature 如 clipboard:paste" />
          <Button size="sm" variant="outline" :disabled="!!busy" @click="requestPermission">
            请求 OS 权限
          </Button>
        </div>
        <div v-if="hostInfo" class="mb-2 rounded border border-border bg-background p-2 text-xs">
          平台: {{ hostInfo.platform }} | SDK: {{ hostInfo.sdkVersion }} | 宿主:
          {{ hostInfo.hostVersion }} | 外观: {{ hostInfo.theme.appearance }}
        </div>
        <div
          v-if="capabilities.length"
          class="grid max-h-40 grid-cols-2 gap-1 overflow-auto rounded border border-border bg-background p-2 text-xs"
        >
          <div
            v-for="cap in capabilities"
            :key="cap.feature"
            class="flex items-center justify-between gap-1 rounded px-1.5 py-0.5"
            :class="cap.supported && cap.authorized ? 'bg-muted/50' : 'opacity-70'"
          >
            <span class="truncate font-mono">{{ cap.feature }}</span>
            <span>{{ cap.supported ? (cap.authorized ? "可用" : "未授权") : "不支持" }}</span>
          </div>
        </div>
        <p v-if="context?.input" class="mt-2 text-xs text-muted-foreground">
          当前入参类型：<code class="font-mono">{{ context.input.kind }}</code>
        </p>
      </div>

      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">2. 交互 UI 与指令互调 (ui.* / commands.*)</h2>
        <div class="flex flex-col gap-2">
          <div class="flex items-center gap-2">
            <Input v-model="subInputText" class="h-8 text-xs" placeholder="Header 搜索框内容" />
            <Button size="sm" :disabled="!!busy" @click="applySubInput">设置 SubInput</Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="clearSubInput">
              隐藏
            </Button>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <Input v-model="windowHeight" class="h-8 w-24 text-xs" placeholder="内容高度" />
            <Button size="sm" variant="outline" :disabled="!!busy" @click="resizeWindow">
              调整内容高度
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="detachWindow">
              分离窗口
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="createWindow">
              新建窗口
            </Button>
          </div>
          <div class="flex items-center gap-2">
            <Input v-model="echoMessage" class="h-8 text-xs" placeholder="子调用消息" />
            <Button size="sm" :disabled="!!busy" @click="callEchoScript">call(echo)</Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="openChildWindow">
              open(child)
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="dispatchWindowHost">
              dispatch
            </Button>
          </div>
        </div>
      </div>
    </div>

    <div class="rounded-lg border border-border bg-card p-3">
      <div class="mb-2 flex items-center justify-between">
        <h2 class="text-sm font-semibold">
          3. 弹窗、轻提示与系统通知 (ui.toast / ui.confirm / notification)
        </h2>
        <span class="text-xs text-muted-foreground">
          支持在主窗口、独立窗口与后台脚本中统一弹出
        </span>
      </div>
      <div class="grid grid-cols-1 gap-3 @lg/demo:grid-cols-2">
        <div class="flex flex-col gap-2 rounded-md border border-border bg-background p-2.5">
          <div class="text-xs font-medium text-foreground">全局轻提示 (ui.toast)</div>
          <div class="flex items-center gap-2">
            <Input v-model="toastTitle" class="h-8 w-36 text-xs" placeholder="可选标题" />
            <Input v-model="toastMessage" class="h-8 flex-1 text-xs" placeholder="提示内容" />
            <Input v-model="toastDuration" class="h-8 w-20 text-xs" placeholder="ms" />
          </div>
          <div class="flex flex-wrap gap-1.5">
            <Button size="sm" variant="outline" :disabled="!!busy" @click="showToast('info')">
              Info
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="showToast('success')">
              Success
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="showToast('warning')">
              Warning
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="showToast('error')">
              Error
            </Button>
            <Button size="sm" variant="secondary" :disabled="!!busy" @click="showLongToast">
              超长换行
            </Button>
            <Button size="sm" variant="secondary" :disabled="!!busy" @click="showStackedToasts">
              连续 3 条
            </Button>
          </div>
        </div>

        <div class="flex flex-col gap-2 rounded-md border border-border bg-background p-2.5">
          <div class="text-xs font-medium text-foreground">
            确认弹窗与系统通知 (ui.confirm / notification)
          </div>
          <div class="flex items-center gap-2">
            <Input v-model="confirmLabel" class="h-8 text-xs" placeholder="确认按钮文案" />
            <Input v-model="cancelLabel" class="h-8 text-xs" placeholder="取消按钮文案" />
          </div>
          <div class="flex flex-wrap gap-1.5">
            <Button size="sm" :disabled="!!busy" @click="showConfirm">默认确认框</Button>
            <Button
              size="sm"
              variant="destructive"
              :disabled="!!busy"
              @click="showDestructiveConfirm"
            >
              危险确认框
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="showCodeConfirm">
              带代码预览
            </Button>
            <Button
              size="sm"
              variant="secondary"
              :disabled="!!busy"
              @click="showSystemNotification"
            >
              OS 系统通知
            </Button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
