import { onBeforeUnmount, reactive, ref } from "vue";
import {
  sol,
  SolError,
  type CapabilityStatus,
  type ClipboardHistoryItem,
  type HostInfo,
  type InvocationContext,
  type PluginWindowState,
  type ProcessEntry,
  type RecentWorkspace,
  type RecordingSnapshot,
  type ScheduleTask,
  type ScrollCaptureState,
  type SearchSuggestion,
  type Unsubscribe,
} from "@sol/sdk";

export interface DemoActionMeta {
  id: string;
  label: string;
  scenario: string;
}

export const ALL_PERMISSIONS = [
  "developer:manage",
  "files:read",
  "files:write",
  "secrets:read",
  "icons:read",
  "assets:export",
  "clipboard:read",
  "clipboard:write",
  "clipboard:history",
  "clipboard:paste",
  "network:interfaces",
  "http",
  "process:list",
  "process:exec",
  "process:terminate",
  "system:lock",
  "system:sleep",
  "system:empty-recycle-bin",
  "system:open-url",
  "workspace:read",
  "workspace:open",
  "screen:capture",
  "screen:record",
  "ocr:recognize",
  "commands:call",
  "commands:dynamic",
  "search:suggest",
  "schedule:manage",
  "system:window",
  "input:simulate",
  "input:listen",
] as const;

/**
 * 声明所有场景视图覆盖的 SDK 方法元数据，用于覆盖率测试与文档自检。
 */
export const SCENARIO_ACTIONS: DemoActionMeta[] = [
  // host
  { id: "host.getInfo", label: "读取宿主信息", scenario: "overview" },
  {
    id: "host.getCapabilities",
    label: `探测 ${ALL_PERMISSIONS.length} 项宿主能力`,
    scenario: "overview",
  },
  { id: "host.requestOsPermission", label: "请求系统权限", scenario: "overview" },
  // ui
  { id: "ui.setSubInput", label: "设置 Header 搜索框", scenario: "overview" },
  { id: "ui.setWindowSize", label: "调整窗口尺寸", scenario: "overview" },
  { id: "ui.toast", label: "弹出 Toast 提示", scenario: "overview" },
  { id: "ui.confirm", label: "弹出确认对话框", scenario: "overview" },
  // commands
  { id: "commands.open", label: "打开指定指令", scenario: "overview" },
  { id: "commands.call", label: "同步调用脚本指令", scenario: "overview" },
  { id: "commands.dispatch", label: "按关键词调度指令", scenario: "overview" },
  { id: "commands.listDynamic", label: "列出动态指令", scenario: "automation" },
  { id: "commands.upsertDynamic", label: "注册/更新动态指令", scenario: "automation" },
  { id: "commands.removeDynamic", label: "移除动态指令", scenario: "automation" },
  { id: "commands.getShortcut", label: "读取指令快捷键", scenario: "automation" },
  { id: "commands.openShortcutSettings", label: "打开快捷键设置", scenario: "automation" },
  { id: "commands.complete", label: "提交完成结果", scenario: "child" },
  { id: "commands.fail", label: "提交失败结果", scenario: "child" },
  // files
  { id: "files.select", label: "选择文件或目录", scenario: "files" },
  { id: "files.selectSave", label: "选择保存路径", scenario: "files" },
  { id: "files.restore", label: "按路径记忆恢复授权", scenario: "files" },
  { id: "files.list", label: "列出目录项", scenario: "files" },
  { id: "files.readText", label: "读取文本文件", scenario: "files" },
  { id: "files.readBinary", label: "读取二进制文件", scenario: "files" },
  { id: "files.writeText", label: "写入文本文件", scenario: "files" },
  { id: "files.mkdir", label: "新建子目录", scenario: "files" },
  { id: "files.remove", label: "删除授权文件", scenario: "files" },
  { id: "files.open", label: "用默认应用打开", scenario: "files" },
  { id: "files.trash", label: "移入系统回收站", scenario: "files" },
  { id: "files.reveal", label: "在文件管理器中定位", scenario: "files" },
  // workspace
  { id: "workspace.recent", label: "读取编辑器最近工作区", scenario: "files" },
  { id: "workspace.open", label: "在新窗口打开工作区", scenario: "files" },
  // storage
  { id: "storage.get", label: "读取 KV 存储", scenario: "net-sys" },
  { id: "storage.set", label: "写入 KV 存储", scenario: "net-sys" },
  { id: "storage.remove", label: "删除 KV 存储", scenario: "net-sys" },
  { id: "storage.keys", label: "列出 KV 键", scenario: "net-sys" },
  { id: "storage.fileRead", label: "读取插件私有文件", scenario: "files" },
  { id: "storage.fileWrite", label: "写入插件私有文件", scenario: "files" },
  { id: "storage.fileRemove", label: "删除插件私有文件", scenario: "files" },
  { id: "storage.fileList", label: "列出插件私有文件", scenario: "files" },
  // screen & assets & ocr & icons
  { id: "screen.sources", label: "枚举屏幕与窗口源", scenario: "media" },
  { id: "screen.createSelection", label: "签发截图选区令牌", scenario: "media" },
  { id: "screen.capture", label: "执行屏幕截图", scenario: "media" },
  { id: "screen.pickColor", label: "从截图资产像素取色", scenario: "media" },
  { id: "screen.getDisplays", label: "获取全部显示器", scenario: "media" },
  { id: "screen.getPrimaryDisplay", label: "获取主显示器", scenario: "media" },
  { id: "screen.getCursorPoint", label: "获取鼠标屏幕坐标", scenario: "media" },
  { id: "screen.getDisplayNearestPoint", label: "按坐标查最近显示器", scenario: "media" },
  { id: "screen.getDisplayMatching", label: "按矩形匹配显示器", scenario: "media" },
  { id: "screen.screenToDipPoint", label: "物理点转 DIP", scenario: "media" },
  { id: "screen.dipToScreenPoint", label: "DIP 转物理点", scenario: "media" },
  { id: "screen.screenToDipRect", label: "物理矩形转 DIP", scenario: "media" },
  { id: "screen.dipToScreenRect", label: "DIP 转物理矩形", scenario: "media" },
  { id: "screen.scroll.start", label: "开始滚动长截图", scenario: "media" },
  { id: "screen.scroll.get", label: "查询长截图状态", scenario: "media" },
  { id: "screen.scroll.finish", label: "完成并拼接长截图", scenario: "media" },
  { id: "screen.scroll.cancel", label: "取消长截图", scenario: "media" },
  { id: "screen.record.devices", label: "枚举录制音频设备", scenario: "media" },
  { id: "screen.record.start", label: "开始屏幕录制", scenario: "media" },
  { id: "screen.record.getCurrent", label: "获取当前录制任务", scenario: "media" },
  { id: "screen.record.get", label: "查询录制任务快照", scenario: "media" },
  { id: "screen.record.setAudio", label: "动态调整录制音轨", scenario: "media" },
  { id: "screen.record.setAnnotations", label: "更新录制标注", scenario: "media" },
  { id: "screen.record.setSelection", label: "调整录制区域", scenario: "media" },
  { id: "screen.record.pause", label: "暂停录制", scenario: "media" },
  { id: "screen.record.resume", label: "继续录制", scenario: "media" },
  { id: "screen.record.stop", label: "停止并生成视频", scenario: "media" },
  { id: "screen.record.cancel", label: "取消录制", scenario: "media" },
  { id: "screen.record.trim", label: "裁剪录制视频", scenario: "media" },
  { id: "screen.record.history", label: "查询录制历史", scenario: "media" },
  { id: "screen.record.deleteHistory", label: "删除录制历史", scenario: "media" },
  { id: "assets.info", label: "查询资产元信息", scenario: "media" },
  { id: "assets.read", label: "读取资产二进制", scenario: "media" },
  { id: "assets.getUrl", label: "获取资产预览 URL", scenario: "media" },
  { id: "assets.createImage", label: "创建测试图片资产", scenario: "media" },
  { id: "assets.editImage", label: "裁剪/马赛克编辑图片", scenario: "media" },
  { id: "assets.retain", label: "增加资产引用计数", scenario: "media" },
  { id: "assets.release", label: "释放资产引用", scenario: "media" },
  { id: "assets.export", label: "导出资产到本地文件", scenario: "media" },
  { id: "ocr.recognize", label: "OCR 识别图像文字", scenario: "media" },
  { id: "icons.resolve", label: "解析系统/文件类型图标", scenario: "media" },
  // schedule & input
  { id: "schedule.request", label: "注册定时任务", scenario: "automation" },
  { id: "schedule.list", label: "列出定时任务", scenario: "automation" },
  { id: "schedule.remove", label: "移除定时任务", scenario: "automation" },
  { id: "input.typeText", label: "模拟键入文本", scenario: "automation" },
  { id: "input.pressKey", label: "模拟组合按键", scenario: "automation" },
  { id: "input.moveMouse", label: "模拟移动鼠标", scenario: "automation" },
  { id: "input.clickMouse", label: "模拟鼠标点击", scenario: "automation" },
  { id: "input.startDrag", label: "模拟原生文件拖拽", scenario: "automation" },
  { id: "input.startKeyListener", label: "开启全局键盘活动监听", scenario: "automation" },
  { id: "input.stopKeyListener", label: "停止全局键盘活动监听", scenario: "automation" },
  { id: "input.startMouseListener", label: "开启全局鼠标活动监听", scenario: "automation" },
  { id: "input.stopMouseListener", label: "停止全局鼠标活动监听", scenario: "automation" },
  // clipboard
  { id: "clipboard.read", label: "读取当前剪贴板", scenario: "clipboard" },
  { id: "clipboard.write", label: "写入复合剪贴板内容", scenario: "clipboard" },
  { id: "clipboard.writeText", label: "写入纯文本", scenario: "clipboard" },
  { id: "clipboard.writeImage", label: "写入图片资产", scenario: "clipboard" },
  { id: "clipboard.writePaths", label: "写入文件路径列表", scenario: "clipboard" },
  { id: "clipboard.writeAsset", label: "写入视频/通用资产", scenario: "clipboard" },
  { id: "clipboard.paste", label: "从历史项回贴", scenario: "clipboard" },
  { id: "clipboard.pasteText", label: "直接回贴文本", scenario: "clipboard" },
  { id: "clipboard.pasteImage", label: "直接回贴图片", scenario: "clipboard" },
  { id: "clipboard.history.list", label: "查询剪贴板历史", scenario: "clipboard" },
  { id: "clipboard.history.get", label: "读取单条历史详情", scenario: "clipboard" },
  { id: "clipboard.history.pin", label: "置顶/取消置顶历史", scenario: "clipboard" },
  { id: "clipboard.history.remove", label: "删除历史项", scenario: "clipboard" },
  // http & network & settings & process & system & log
  { id: "http.getAuthStatus", label: "查看 HTTP 授权状态", scenario: "net-sys" },
  { id: "http.authorize", label: "请求域名授权", scenario: "net-sys" },
  { id: "http.request", label: "发送 HTTP 请求", scenario: "net-sys" },
  { id: "http.stream", label: "发送 SSE 流式请求", scenario: "net-sys" },
  { id: "network.interfaces", label: "列出网卡信息", scenario: "net-sys" },
  { id: "network.getLocalIp", label: "获取本机首选 IP", scenario: "net-sys" },
  { id: "settings.get", label: "读取插件设置", scenario: "net-sys" },
  { id: "settings.set", label: "更新插件设置", scenario: "net-sys" },
  { id: "settings.reset", label: "重置默认设置", scenario: "net-sys" },
  { id: "settings.hasSecret", label: "检查凭据是否存在", scenario: "net-sys" },
  { id: "settings.setSecret", label: "写入系统凭据", scenario: "net-sys" },
  { id: "settings.getSecret", label: "读取系统凭据摘要", scenario: "net-sys" },
  { id: "settings.removeSecret", label: "删除系统凭据", scenario: "net-sys" },
  { id: "process.list", label: "列出系统进程", scenario: "net-sys" },
  { id: "process.exec", label: "在授权目录执行命令", scenario: "files" },
  { id: "process.terminate", label: "终止指定进程", scenario: "net-sys" },
  { id: "system.getPath", label: "解析系统标准目录", scenario: "net-sys" },
  { id: "system.beep", label: "播放系统提示音", scenario: "net-sys" },
  { id: "system.getActiveWindow", label: "获取当前前台窗口", scenario: "net-sys" },
  { id: "system.getCurrentBrowserUrl", label: "获取当前浏览器标签 URL", scenario: "net-sys" },
  { id: "system.getCurrentFolderPath", label: "获取当前资源管理器路径", scenario: "net-sys" },
  { id: "system.openUrl", label: "用默认浏览器打开 URL", scenario: "net-sys" },
  { id: "system.run", label: "执行系统动作（需确认）", scenario: "net-sys" },
  { id: "log.debug", label: "记录 Debug 日志", scenario: "net-sys" },
  { id: "log.info", label: "记录 Info 日志", scenario: "net-sys" },
  { id: "log.warn", label: "记录 Warn 日志", scenario: "net-sys" },
  { id: "log.error", label: "记录 Error 日志", scenario: "net-sys" },
  // developer
  { id: "developer.createProject", label: "创建插件工程", scenario: "dev" },
  { id: "developer.projectInfo", label: "读取工程信息", scenario: "dev" },
  { id: "developer.updateProject", label: "更新工程清单", scenario: "dev" },
  { id: "developer.register", label: "注册开发预览", scenario: "dev" },
  { id: "developer.reload", label: "重载开发插件", scenario: "dev" },
  { id: "developer.open", label: "打开开发插件指令", scenario: "dev" },
  { id: "developer.stop", label: "停止开发预览", scenario: "dev" },
  { id: "developer.validate", label: "校验插件清单", scenario: "dev" },
  { id: "developer.package", label: "打包插件产物", scenario: "dev" },
  { id: "developer.reveal", label: "定位工程目录", scenario: "dev" },
  // window
  { id: "window.getState", label: "读取窗口状态", scenario: "window" },
  { id: "window.hide", label: "隐藏窗口", scenario: "window" },
  { id: "window.show", label: "显示窗口", scenario: "window" },
  { id: "window.close", label: "关闭/返回窗口", scenario: "window" },
  { id: "window.detach", label: "分离为独立窗口", scenario: "window" },
  { id: "window.create", label: "新建独立窗口", scenario: "window" },
  { id: "window.minimize", label: "最小化窗口", scenario: "window" },
  { id: "window.maximize", label: "最大化窗口", scenario: "window" },
  { id: "window.unmaximize", label: "还原窗口", scenario: "window" },
  { id: "window.setFullscreen", label: "切换全屏", scenario: "window" },
  { id: "window.setBounds", label: "设置窗口位置与尺寸", scenario: "window" },
  { id: "window.setResizable", label: "切换可缩放", scenario: "window" },
  { id: "window.setSkipTaskbar", label: "切换任务栏显示", scenario: "window" },
  { id: "window.setAlwaysOnTop", label: "切换窗口置顶", scenario: "window" },
  { id: "window.setTransparent", label: "切换窗口透明", scenario: "window" },
  { id: "window.setIgnoreCursorEvents", label: "切换鼠标穿透", scenario: "window" },
  { id: "window.startDragging", label: "拖动窗口", scenario: "window" },
  { id: "window.startResize", label: "边缘缩放窗口", scenario: "window" },
  { id: "window.setTitle", label: "设置窗口标题", scenario: "window" },
  { id: "window.setHeader", label: "切换宿主 Header", scenario: "window" },
  { id: "window.setEscapeEnabled", label: "切换 Esc 键行为", scenario: "window" },
];

export const EVENT_METHODS = [
  "lifecycle.onEnter",
  "lifecycle.onShow",
  "lifecycle.onHide",
  "lifecycle.onDetached",
  "lifecycle.onAttached",
  "lifecycle.onLeave",
  "lifecycle.onDispose",
  "host.onThemeChange",
  "host.onLocaleChange",
  "ui.onSubInput",
  "ui.onHeaderKey",
  "ui.onDefaultAction",
  "window.onStateChange",
  "window.onContextMenu",
  "settings.onChange",
  "clipboard.onChange",
  "clipboard.history.onChange",
  "schedule.onTrigger",
  "search.onProvide",
  "input.onKeyActivity",
  "input.onMouseActivity",
] as const;

export const SCRIPT_METHODS = ["commands.register", "commands.ready"] as const;

function formatOutput(value: unknown): string {
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function formatSolError(err: unknown): string {
  if (err instanceof SolError) return `${err.code}: ${err.message}`;
  if (err && typeof err === "object" && "code" in err && "message" in err) {
    return `${String((err as { code: unknown }).code)}: ${String((err as { message: unknown }).message)}`;
  }
  return err instanceof Error ? err.message : String(err);
}

const context = ref<InvocationContext | null>(null);
const hostInfo = ref<HostInfo | null>(null);
const capabilities = ref<CapabilityStatus[]>([]);
const supported = ref(new Set<string>());
const windowState = ref<PluginWindowState | null>(null);
const output = ref("就绪：选择下方场景中的任意能力开始交互。");
const error = ref("");
const busy = ref("");
const lastAction = ref("");
const events = ref<string[]>([]);
const activeRoute = ref("demo");

// 共享的跨场景数据状态
const sharedState = reactive({
  selectedPaths: [] as Array<{
    kind: string;
    pathToken: string;
    name: string;
    displayPath: string;
  }>,
  workspaces: [] as RecentWorkspace[],
  imageAssetId: "",
  videoAssetId: "",
  scrollState: null as ScrollCaptureState | null,
  recordSnapshot: null as RecordingSnapshot | null,
  historyItems: [] as ClipboardHistoryItem[],
  processes: [] as ProcessEntry[],
  schedules: [] as ScheduleTask[],
  scheduleTriggerCount: 0,
  lastScheduleTrigger: null as { code: string; triggeredAt: number } | null,
  searchSuggestions: [
    { id: "demo-1", title: "在 SDK 实验室中打开", subtitle: "由 sol.search.onProvide 实时返回" },
    { id: "demo-2", title: "查看系统信息", subtitle: "演示不进入插件直接选中处理" },
  ] as Array<{ id: string; title: string; subtitle?: string }>,
  subInputValue: "",
});

function pushEvent(text: string) {
  const time = new Date().toLocaleTimeString("zh-CN", { hour12: false });
  events.value = [`[${time}] ${text}`, ...events.value].slice(0, 60);
}

async function runStep<T>(
  id: string,
  label: string,
  fn: () => Promise<T> | T,
): Promise<T | undefined> {
  busy.value = id;
  lastAction.value = label;
  error.value = "";
  try {
    const result = await fn();
    output.value = result === undefined ? "完成（无返回值）" : formatOutput(result);
    sol.log.info(`SDK Demo [${id}] succeeded`);
    return result;
  } catch (err) {
    error.value = formatSolError(err);
    sol.log.warn(`SDK Demo [${id}] failed: ${error.value}`);
    return undefined;
  } finally {
    busy.value = "";
  }
}

let initialized = false;
let subscribers = 0;
let unsubscribers: Unsubscribe[] = [];

function setupSubscriptions() {
  if (initialized) return;
  initialized = true;
  unsubscribers = [
    sol.lifecycle.onEnter((ctx) => {
      context.value = ctx;
      void sol.host
        .getCapabilities(["system:window", "system:browser-url", "input:simulate", "input:listen"])
        .then((items) => {
          supported.value = new Set(
            items.filter((item) => item.supported).map((item) => item.feature),
          );
        })
        .catch(() => supported.value.clear());
      activeRoute.value = ctx.commandCode || "demo";
      pushEvent(`lifecycle.onEnter: ${ctx.commandCode} (${ctx.trigger})`);
    }),
    sol.lifecycle.onShow(() => pushEvent("lifecycle.onShow")),
    sol.lifecycle.onHide(() => pushEvent("lifecycle.onHide")),
    sol.lifecycle.onDetached(() => pushEvent("lifecycle.onDetached")),
    sol.lifecycle.onAttached(() => pushEvent("lifecycle.onAttached")),
    sol.lifecycle.onLeave(() => pushEvent("lifecycle.onLeave")),
    sol.lifecycle.onDispose(() => pushEvent("lifecycle.onDispose")),
    sol.host.onThemeChange((theme) => pushEvent(`host.onThemeChange: ${theme.appearance}`)),
    sol.host.onLocaleChange((locale) => pushEvent(`host.onLocaleChange: ${locale}`)),
    sol.ui.onSubInput((ev) => {
      sharedState.subInputValue = ev.value;
      pushEvent(`ui.onSubInput: ${ev.event} (${ev.value})`);
    }),
    sol.ui.onHeaderKey((ev) => pushEvent(`ui.onHeaderKey: ${ev.key}`)),
    sol.ui.onDefaultAction((ev) => pushEvent(`ui.onDefaultAction: ${ev.action}`)),
    sol.window.onStateChange((state) => {
      windowState.value = state;
      pushEvent(`window.onStateChange: ${state.presentation}`);
    }),
    sol.settings.onChange((snapshot) => pushEvent(`settings.onChange: rev ${snapshot.revision}`)),
    sol.clipboard.onChange(() => pushEvent("clipboard.onChange")),
    sol.clipboard.history.onChange(() => pushEvent("clipboard.history.onChange")),
    sol.schedule.onTrigger((ev) => {
      sharedState.scheduleTriggerCount += 1;
      sharedState.lastScheduleTrigger = ev;
      pushEvent(`schedule.onTrigger: ${ev.code} @ ${ev.triggeredAt}`);
    }),
    sol.search.onProvide(
      (ctx): SearchSuggestion[] => {
        pushEvent(`search.onProvide query: "${ctx.query}"`);
        const q = ctx.query.trim().toLowerCase();
        return sharedState.searchSuggestions
          .filter(
            (item) =>
              !q ||
              item.title.toLowerCase().includes(q) ||
              (item.subtitle ?? "").toLowerCase().includes(q),
          )
          .map((item) => ({ ...item }));
      },
      (ctx) => {
        pushEvent(`search.onProvide select: ${ctx.suggestion.id}`);
        return ctx.suggestion.id === "demo-1";
      },
    ),
  ];
  void sol.commands.ready();
}

function teardownSubscriptions() {
  for (const off of unsubscribers) off();
  unsubscribers = [];
  initialized = false;
}

export function useLabRuntime() {
  subscribers += 1;
  setupSubscriptions();
  onBeforeUnmount(() => {
    subscribers -= 1;
    if (subscribers <= 0) {
      subscribers = 0;
      teardownSubscriptions();
    }
  });

  return {
    context,
    supported,
    pluginId: () => {
      const id = context.value?.commandId.split(":")[0];
      if (!id) throw new Error("尚未进入插件指令");
      return id;
    },
    hostInfo,
    capabilities,
    windowState,
    output,
    error,
    busy,
    lastAction,
    events,
    activeRoute,
    sharedState,
    pushEvent,
    runStep,
    clearEvents: () => {
      events.value = [];
    },
    invocationOptions: () =>
      context.value ? { invocationId: context.value.invocationId } : undefined,
  };
}
