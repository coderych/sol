import { onBeforeUnmount, reactive, ref, shallowRef } from "vue";
import {
  sol,
  SolError,
  type AssetUrl,
  type CallOptions,
  type CaptureSelection,
  type CaptureSource,
  type ClipboardContent,
  type ClipboardHistoryItem,
  type InvocationContext,
  type PathItem,
  type ProcessEntry,
  type RecordingSnapshot,
  type ScrollCaptureState,
  type Unsubscribe,
} from "@sol/sdk";

export const eventMethods = [
  "host.onThemeChange",
  "lifecycle.onEnter",
  "lifecycle.onVisibilityChange",
  "lifecycle.onPresentationChange",
  "lifecycle.onLeave",
  "lifecycle.onDispose",
  "ui.onSubInput",
  "settings.onChange",
  "clipboard.onChange",
  "clipboard.history.onChange",
  "screen.scroll.onProgress",
  "screen.record.onProgress",
];
export const scriptMethods = ["commands.register", "commands.ready"];
export interface DemoAction {
  id: string;
  label: string;
  execute: () => unknown;
  confirm?: string;
}

export function useDemo() {
  const context = shallowRef<InvocationContext | null>(null);
  const hostInfo = ref<unknown>(null);
  const capabilities = ref<unknown>(null);
  const output = ref("");
  const error = ref("");
  const busy = ref("");
  const events = ref<string[]>([]);
  const imageId = ref("");
  const preview = ref("");
  const paths = ref<PathItem[]>([]);
  const destination = ref<PathItem | null>(null);
  const clipboard = ref<ClipboardContent | null>(null);
  const history = ref<ClipboardHistoryItem[]>([]);
  const processes = ref<ProcessEntry[]>([]);
  const sources = ref<CaptureSource[]>([]);
  const selection = ref<CaptureSelection | null>(null);
  const recording = ref<RecordingSnapshot | null>(null);
  const scroll = ref<ScrollCaptureState | null>(null);
  const form = reactive({
    text: "Hello from Sol SDK",
    secret: "",
    httpUrl: "https://httpbin.org/get",
    browserUrl: "https://example.com",
    feature: "screen:capture",
    relativePath: "sol-sdk-demo.txt",
    historyId: "",
    processIndex: "",
    sourceId: "",
    selectMode: "region" as "region" | "window" | "display",
    format: "mp4" as "mp4" | "gif",
    systemAudio: false,
    microphone: false,
    systemDevice: "",
    microphoneDevice: "",
    x: 0,
    y: 0,
    projectId: "com.example.sdk-sample",
    registeredId: "",
    template: "mixed" as "script" | "ui" | "mixed",
    escapeEnabled: true,
    pinned: false,
  });
  const devices = ref<Awaited<ReturnType<typeof sol.screen.record.devices>>>([]);
  let currentUrl: AssetUrl | null = null;
  const retained = new Set<string>();
  let scrollSubscription: Unsubscribe | undefined;
  let recordSubscription: Unsubscribe | undefined;
  let controller: AbortController | undefined;
  const note = (name: string, data?: unknown) => {
    events.value.unshift(
      `${new Date().toLocaleTimeString()} ${name}${data === undefined ? "" : " · " + JSON.stringify(data)}`,
    );
    events.value = events.value.slice(0, 40);
  };
  const options = (): CallOptions => ({
    invocationId: context.value?.invocationId,
    signal: controller
      ? AbortSignal.any([controller.signal, ...(context.value ? [context.value.signal] : [])])
      : context.value?.signal,
  });
  const required = <T>(value: T | null | undefined | "", message: string): T => {
    if (value === null || value === undefined || value === "")
      throw new SolError("INVALID_ARGUMENT", message);
    return value as T;
  };
  const asset = () => required(imageId.value, "先创建图片、截图或选择图片输入。");
  const root = () => required(paths.value[0], "先选择文件或目录。").pathToken;
  const target = () => required(selection.value, "先选择捕获目标。");
  const historyItem = () =>
    required(
      history.value.find((item) => item.id === form.historyId),
      "先读取历史并选择一项。",
    );
  const task = () => required(recording.value, "先启动或恢复录制。").taskId;
  const scrollTask = () => required(scroll.value, "先启动滚动截图。").taskId;
  async function showAsset(id: string) {
    currentUrl?.release();
    currentUrl = null;
    preview.value = "";
    imageId.value = id;
    currentUrl = await sol.assets.getUrl(id, options());
    preview.value = currentUrl.url;
  }
  const clean = () => {
    currentUrl?.release();
    currentUrl = null;
    scrollSubscription?.();
    recordSubscription?.();
    controller?.abort();
    for (const id of retained) void sol.assets.release(id).catch(() => {});
    retained.clear();
  };
  const unsubscribers = [
    sol.lifecycle.onEnter((next) => {
      context.value = next;
      note("lifecycle.onEnter", { commandCode: next.commandCode, invocationId: next.invocationId });
      if (next.input?.kind === "image")
        void showAsset(next.input.assetId).catch((cause) => {
          error.value = String(cause);
        });
      if (next.input?.kind === "paths") paths.value = next.input.items;
    }),
    sol.lifecycle.onVisibilityChange((visible) => note("lifecycle.onVisibilityChange", visible)),
    sol.lifecycle.onPresentationChange((presentation) =>
      note("lifecycle.onPresentationChange", presentation),
    ),
    sol.lifecycle.onLeave((reason) => {
      note("lifecycle.onLeave", reason);
      context.value = null;
      controller?.abort();
    }),
    sol.lifecycle.onDispose(() => {
      note("lifecycle.onDispose");
      clean();
    }),
    sol.host.onThemeChange((theme) => note("host.onThemeChange", theme)),
    sol.ui.onSubInput((event) => {
      form.text = event.value;
      note("ui.onSubInput", event);
    }),
    sol.settings.onChange((snapshot) => note("settings.onChange", { revision: snapshot.revision })),
    sol.clipboard.onChange(() => note("clipboard.onChange")),
    sol.clipboard.history.onChange(() => note("clipboard.history.onChange")),
  ];
  onBeforeUnmount(() => {
    clean();
    for (const unsubscribe of unsubscribers) unsubscribe();
  });
  const tracks = () => ({
    systemAudio: {
      enabled: form.systemAudio,
      ...(form.systemDevice ? { deviceId: form.systemDevice } : {}),
      volume: 1,
    },
    microphone: {
      enabled: form.microphone,
      ...(form.microphoneDevice ? { deviceId: form.microphoneDevice } : {}),
      volume: 1,
    },
  });
  const actions: DemoAction[] = [
    {
      id: "host.getInfo",
      label: "读取宿主信息",
      execute: async () => (hostInfo.value = await sol.host.getInfo()),
    },
    {
      id: "host.getCapabilities",
      label: "查询全部权限与平台能力",
      execute: async () =>
        (capabilities.value = await sol.host.getCapabilities([
          "files:read",
          "files:write",
          "notifications:show",
          "developer:manage",
          "secrets:read",
          "icons:read",
          "assets:export",
          "clipboard:read",
          "clipboard:write",
          "clipboard:history",
          "clipboard:paste",
          "network:interfaces",
          "browser:open",
          "http",
          "process:list",
          "process:terminate",
          "system:lock",
          "system:sleep",
          "system:empty-recycle-bin",
          "screen:capture",
          "screen:record",
          "ocr:recognize",
          "commands:call",
        ])),
    },
    {
      id: "host.requestOsPermission",
      label: "请求所选系统权限",
      execute: () => sol.host.requestOsPermission(form.feature, options()),
    },
    {
      id: "commands.open",
      label: "打开子页面",
      execute: () =>
        sol.commands.open(
          required(context.value, "请从 SDK 演示命令进入。").commandId.split(":")[0] + ":child",
          { query: form.text },
          options(),
        ),
    },
    {
      id: "commands.call",
      label: "调用脚本并等待结果",
      execute: () =>
        sol.commands.call(
          required(context.value, "请从 SDK 演示命令进入。").commandId.split(":")[0] + ":echo",
          { args: { message: form.text } },
          options(),
        ),
    },
    {
      id: "commands.complete",
      label: "完成当前调用",
      execute: () =>
        sol.commands.complete(required(context.value, "请从 SDK 演示命令进入。").invocationId, {
          data: { demo: "completed" },
        }),
    },
    {
      id: "commands.fail",
      label: "提交演示失败",
      execute: () =>
        sol.commands.fail(
          required(context.value, "请从 SDK 演示命令进入。").invocationId,
          new SolError("INVALID_ARGUMENT", "由用户触发的演示失败"),
        ),
    },
    {
      id: "ui.setSubInput",
      label: "显示宿主输入框",
      execute: () => sol.ui.setSubInput({ value: form.text, placeholder: "SDK 子输入演示" }),
    },
    {
      id: "ui.toast",
      label: "显示提示",
      execute: () => sol.ui.toast({ message: form.text, tone: "success" }),
    },
    {
      id: "ui.confirm",
      label: "显示确认对话框",
      execute: () => sol.ui.confirm({ title: "SDK 演示", message: form.text }),
    },
    { id: "window.hide", label: "隐藏窗口（用唤起快捷键恢复）", execute: () => sol.window.hide() },
    { id: "window.show", label: "显示窗口", execute: () => sol.window.show() },
    { id: "window.close", label: "关闭当前页面", execute: () => sol.window.close() },
    { id: "window.detach", label: "分离当前页面", execute: () => sol.window.detach() },
    {
      id: "window.setAlwaysOnTop",
      label: "应用置顶开关（分离窗口）",
      execute: () => sol.window.setAlwaysOnTop(form.pinned),
    },
    {
      id: "window.setEscapeEnabled",
      label: "应用 Esc 开关",
      execute: () => sol.window.setEscapeEnabled(form.escapeEnabled),
    },
    {
      id: "window.pinImage",
      label: "图片贴图",
      execute: () => sol.window.pinImage(asset(), options()),
    },
    { id: "settings.get", label: "读取配置", execute: () => sol.settings.get() },
    {
      id: "settings.set",
      label: "保存演示文字",
      execute: async () => {
        const snapshot = await sol.settings.get();
        return sol.settings.set(
          { ...snapshot.values, message: form.text },
          { ...options(), expectedRevision: snapshot.revision },
        );
      },
    },
    {
      id: "settings.reset",
      label: "重置演示配置",
      confirm: "恢复本演示插件的默认配置。",
      execute: async () => {
        const snapshot = await sol.settings.get();
        return sol.settings.reset({ ...options(), expectedRevision: snapshot.revision });
      },
    },
    {
      id: "settings.hasSecret",
      label: "检查演示密钥",
      execute: () => sol.settings.hasSecret("demoSecret"),
    },
    {
      id: "settings.setSecret",
      label: "保存演示密钥",
      execute: async () => {
        await sol.settings.setSecret("demoSecret", required(form.secret, "请输入演示密钥。"));
        form.secret = "";
      },
    },
    {
      id: "settings.getSecret",
      label: "读取演示密钥（只显示长度）",
      execute: async () => {
        const secret = await sol.settings.getSecret("demoSecret");
        return { exists: secret !== null, length: secret?.length ?? 0 };
      },
    },
    {
      id: "settings.removeSecret",
      label: "移除演示密钥",
      confirm: "删除本演示插件保存的演示密钥。",
      execute: () => sol.settings.removeSecret("demoSecret"),
    },
    { id: "storage.get", label: "读取演示 KV", execute: () => sol.storage.get("demo:message") },
    {
      id: "storage.set",
      label: "保存演示 KV",
      execute: () => sol.storage.set("demo:message", form.text),
    },
    {
      id: "storage.remove",
      label: "删除演示 KV",
      execute: () => sol.storage.remove("demo:message"),
    },
    { id: "storage.keys", label: "列出演示 KV", execute: () => sol.storage.keys("demo:") },
    {
      id: "files.select",
      label: "选择文件或目录",
      execute: async () =>
        (paths.value = await sol.files.select(
          { mode: "directory", access: "read-write" },
          options(),
        )),
    },
    {
      id: "files.readText",
      label: "读取相对路径文本",
      execute: () => sol.files.readText(root(), form.relativePath, options()),
    },
    {
      id: "files.writeText",
      label: "写入相对路径文本",
      confirm: "在所选目录写入文本；同名文件将覆盖。",
      execute: () => sol.files.writeText(root(), form.relativePath, form.text, true, options()),
    },
    {
      id: "files.reveal",
      label: "在文件管理器显示",
      execute: () => sol.files.reveal(root(), options()),
    },
    {
      id: "developer.createProject",
      label: "创建插件工程",
      confirm: "在所选空目录创建示例插件工程。",
      execute: () =>
        sol.developer.createProject(
          { rootToken: root(), id: form.projectId, name: "SDK 示例工程", template: form.template },
          options(),
        ),
    },
    {
      id: "developer.validate",
      label: "校验构建目录",
      execute: () => sol.developer.validate(root(), options()),
    },
    {
      id: "developer.register",
      label: "导入构建目录",
      confirm: "把所选构建注册到本机 Sol。",
      execute: async () =>
        (form.registeredId = await sol.developer.register(root(), null, options())),
    },
    {
      id: "developer.reload",
      label: "重载已注册插件",
      execute: () =>
        sol.developer.reload(required(form.registeredId, "先导入构建目录。"), options()),
    },
    {
      id: "developer.package",
      label: "打包到输出目录",
      execute: async () => {
        const id = await sol.developer.package(
          root(),
          required(destination.value, "先选择打包输出目录。").pathToken,
          options(),
        );
        imageId.value = id;
        return { assetId: id };
      },
    },
    {
      id: "notification.show",
      label: "发送系统通知",
      execute: () => sol.notification.show({ title: "Sol SDK", body: form.text }, options()),
    },
    {
      id: "icons.resolve",
      label: "解析系统图标",
      execute: async () => {
        const icon = await sol.icons.resolve({
          source: { kind: "system", object: "clipboard" },
          size: 64,
        });
        await showAsset(icon.assetId);
        return icon;
      },
    },
    {
      id: "assets.createImage",
      label: "创建示例图片",
      execute: async () => {
        const canvas = document.createElement("canvas");
        canvas.width = 480;
        canvas.height = 240;
        const drawing = canvas.getContext("2d")!;
        drawing.fillStyle = "#f4f2ed";
        drawing.fillRect(0, 0, 480, 240);
        drawing.fillStyle = "#292b2d";
        drawing.font = "32px sans-serif";
        drawing.fillText("Sol SDK Demo", 32, 76);
        drawing.font = "20px sans-serif";
        drawing.fillText(form.text.slice(0, 30), 32, 130);
        const blob = await new Promise<Blob>((resolve) =>
          canvas.toBlob((value) => resolve(value!), "image/png"),
        );
        const image = await sol.assets.createImage(
          { bytes: new Uint8Array(await blob.arrayBuffer()), mimeType: "image/png" },
          options(),
        );
        await showAsset(image.assetId);
        return image;
      },
    },
    { id: "assets.info", label: "读取资产信息", execute: () => sol.assets.info(asset()) },
    {
      id: "assets.read",
      label: "读取资产字节",
      execute: async () => ({ byteSize: (await sol.assets.read(asset())).byteLength }),
    },
    {
      id: "assets.getUrl",
      label: "获取预览 URL",
      execute: async () => {
        await showAsset(asset());
        return { preview: "已更新" };
      },
    },
    {
      id: "assets.editImage",
      label: "标注与遮盖",
      execute: async () => {
        const image = await sol.assets.editImage(asset(), {
          annotations: [
            {
              kind: "rectangle",
              rect: { x: 12, y: 12, width: 180, height: 90 },
              color: "#d44832",
              width: 3,
            },
          ],
          redactions: [
            { rect: { x: 20, y: 150, width: 100, height: 30 }, mode: "mosaic", blockSize: 8 },
          ],
        });
        await showAsset(image.assetId);
        return image;
      },
    },
    {
      id: "assets.retain",
      label: "保留资产引用",
      execute: async () => {
        const id = asset();
        if (!retained.has(id)) {
          await sol.assets.retain(id);
          retained.add(id);
        }
        return { retained: [...retained] };
      },
    },
    {
      id: "assets.release",
      label: "释放保留引用",
      execute: async () => {
        const id = asset();
        if (retained.delete(id)) await sol.assets.release(id);
        return { retained: [...retained] };
      },
    },
    {
      id: "assets.export",
      label: "导出当前资产",
      execute: () => sol.assets.export(asset(), { suggestedName: "sol-sdk-demo" }, options()),
    },
    {
      id: "clipboard.read",
      label: "读取剪贴板",
      execute: async () => (clipboard.value = await sol.clipboard.read(options())),
    },
    {
      id: "clipboard.write",
      label: "写入文本与 HTML",
      execute: () =>
        sol.clipboard.write(
          {
            primary: {
              kind: "text",
              text: form.text,
              html: "<p>Sol SDK <strong>Demo</strong></p>",
            },
            alternatives: [],
          },
          options(),
        ),
    },
    {
      id: "clipboard.writeText",
      label: "复制演示文字",
      execute: () => sol.clipboard.writeText(form.text, options()),
    },
    {
      id: "clipboard.writeImage",
      label: "复制当前图片",
      execute: () => sol.clipboard.writeImage(asset(), options()),
    },
    {
      id: "clipboard.writePaths",
      label: "复制所选路径",
      execute: () =>
        sol.clipboard.writePaths([required(paths.value[0], "先选择文件或目录。")], options()),
    },
    {
      id: "clipboard.paste",
      label: "回贴所选历史",
      execute: () => sol.clipboard.paste(historyItem().id, options()),
    },
    {
      id: "clipboard.history.list",
      label: "读取最近历史",
      execute: async () => {
        const page = await sol.clipboard.history.list({ limit: 20 });
        history.value = page.items;
        form.historyId = page.items[0]?.id ?? "";
        return page;
      },
    },
    {
      id: "clipboard.history.get",
      label: "读取所选历史",
      execute: () => sol.clipboard.history.get(historyItem().id),
    },
    {
      id: "clipboard.history.pin",
      label: "固定 / 取消固定",
      execute: async () => {
        const item = historyItem();
        await sol.clipboard.history.pin(item.id, !item.pinned);
        item.pinned = !item.pinned;
      },
    },
    {
      id: "clipboard.history.remove",
      label: "删除所选历史",
      confirm: "删除所选历史记录，包括该项持有的快照引用。",
      execute: async () => {
        const item = historyItem();
        await sol.clipboard.history.remove([item.id]);
        history.value = history.value.filter((entry) => entry.id !== item.id);
        form.historyId = history.value[0]?.id ?? "";
      },
    },
    {
      id: "network.interfaces",
      label: "枚举网络接口",
      execute: () => sol.network.interfaces(options()),
    },
    {
      id: "network.getLocalIp",
      label: "读取本机 IPv4",
      execute: () => sol.network.getLocalIp({ family: "ipv4" }, options()),
    },
    {
      id: "browser.open",
      label: "用默认浏览器打开 URL",
      execute: () => sol.browser.open(form.browserUrl, options()),
    },
    {
      id: "http.request",
      label: "发送 HTTP 请求",
      execute: () => sol.http.request({ url: form.httpUrl, responseType: "json" }, options()),
    },
    {
      id: "process.list",
      label: "枚举进程",
      execute: async () => {
        processes.value = await sol.process.list();
        form.processIndex = "";
        return processes.value;
      },
    },
    {
      id: "process.terminate",
      label: "结束所选进程",
      confirm: "结束下方选中的进程，未保存的数据可能丢失。",
      execute: () =>
        sol.process.terminate(
          required(
            form.processIndex === "" ? null : processes.value[Number(form.processIndex)],
            "先选择可结束的进程。",
          ),
          "graceful",
          options(),
        ),
    },
    {
      id: "system.run",
      label: "执行所选系统操作",
      confirm: "执行下方选中的系统操作；清空回收站不可撤销。",
      execute: () => sol.system.run(systemAction.value, options()),
    },
    {
      id: "screen.sources",
      label: "枚举捕获来源",
      execute: async () => (sources.value = await sol.screen.sources(options())),
    },
    {
      id: "screen.select",
      label: "交互选择捕获目标",
      execute: async () => (selection.value = await sol.screen.select(form.selectMode, options())),
    },
    {
      id: "screen.createSelection",
      label: "签发所选来源边界",
      execute: async () => {
        const source = required(
          sources.value.find((item) => item.id === form.sourceId),
          "先枚举并选择来源。",
        );
        selection.value = await sol.screen.createSelection(
          { sourceId: source.id, mode: source.kind, rect: source.bounds },
          options(),
        );
        return selection.value;
      },
    },
    {
      id: "screen.capture",
      label: "截图",
      execute: async () => {
        const image = await sol.screen.capture(
          { selection: target(), includeCursor: true },
          options(),
        );
        await showAsset(image.assetId);
        return image;
      },
    },
    {
      id: "screen.pickColor",
      label: "读取图片坐标颜色",
      execute: () => sol.screen.pickColor(asset(), { x: Number(form.x), y: Number(form.y) }),
    },
    {
      id: "screen.scroll.start",
      label: "启动手动滚动截图",
      execute: async () => {
        scrollSubscription?.();
        scroll.value = await sol.screen.scroll.start(
          { selection: target(), mode: "manual" },
          options(),
        );
        scrollSubscription = sol.screen.scroll.onProgress(scroll.value.taskId, (state) => {
          scroll.value = state;
          note("screen.scroll.onProgress", state);
        });
        return scroll.value;
      },
    },
    {
      id: "screen.scroll.get",
      label: "读取滚动截图状态",
      execute: async () => (scroll.value = await sol.screen.scroll.get(scrollTask())),
    },
    {
      id: "screen.scroll.finish",
      label: "结束滚动截图",
      execute: async () => {
        const image = await sol.screen.scroll.finish(scrollTask(), options());
        await showAsset(image.assetId);
        scrollSubscription?.();
        return image;
      },
    },
    {
      id: "screen.scroll.cancel",
      label: "取消滚动截图",
      execute: async () => {
        await sol.screen.scroll.cancel(scrollTask());
        scrollSubscription?.();
        scroll.value = null;
      },
    },
    {
      id: "screen.record.devices",
      label: "枚举音频设备",
      execute: async () => (devices.value = await sol.screen.record.devices()),
    },
    {
      id: "screen.record.start",
      label: "启动 MP4 / GIF 录制",
      execute: async () => {
        recordSubscription?.();
        recording.value = await sol.screen.record.start(
          { selection: target(), format: form.format, fps: 15, ...tracks(), includeCursor: true },
          options(),
        );
        watchRecording();
        return recording.value;
      },
    },
    {
      id: "screen.record.getCurrent",
      label: "恢复当前录制",
      execute: async () => {
        recording.value = await sol.screen.record.getCurrent();
        if (recording.value) watchRecording();
        return recording.value;
      },
    },
    {
      id: "screen.record.get",
      label: "读取录制状态",
      execute: async () => (recording.value = await sol.screen.record.get(task())),
    },
    {
      id: "screen.record.setAudio",
      label: "应用双音源开关",
      execute: async () => (recording.value = await sol.screen.record.setAudio(task(), tracks())),
    },
    {
      id: "screen.record.setAnnotations",
      label: "设置录制标注",
      execute: () =>
        sol.screen.record.setAnnotations(task(), [
          {
            kind: "text",
            point: { x: 20, y: 20 },
            text: "SDK Demo",
            color: "#ffffff",
            fontSize: 24,
          },
        ]),
    },
    {
      id: "screen.record.pause",
      label: "暂停录制",
      execute: async () => (recording.value = await sol.screen.record.pause(task())),
    },
    {
      id: "screen.record.resume",
      label: "继续录制",
      execute: async () => (recording.value = await sol.screen.record.resume(task())),
    },
    {
      id: "screen.record.stop",
      label: "停止并预览录制",
      execute: async () => {
        const result = await sol.screen.record.stop(task(), options());
        await showAsset(result.asset.id);
        recordSubscription?.();
        recording.value = await sol.screen.record.get(result.taskId);
        return result;
      },
    },
    {
      id: "screen.record.cancel",
      label: "取消录制",
      execute: async () => {
        await sol.screen.record.cancel(task());
        recordSubscription?.();
        recording.value = null;
      },
    },
    {
      id: "ocr.recognize",
      label: "识别当前图片文字",
      execute: () => sol.ocr.recognize(asset(), {}, options()),
    },
    ...(["debug", "info", "warn", "error"] as const).map((level) => ({
      id: `log.${level}`,
      label: `写入 ${level} 演示日志`,
      execute: () => sol.log[level]("SDK demo log", { category: "demo", level }),
    })),
  ];
  const systemAction = ref<"lock" | "sleep" | "empty-recycle-bin">("lock");
  function watchRecording() {
    recordSubscription?.();
    recordSubscription = sol.screen.record.onProgress(task(), (state) => {
      recording.value = state;
      note("screen.record.onProgress", { state: state.state, elapsedMs: state.elapsedMs });
    });
  }
  async function run(action: DemoAction) {
    if (busy.value) return;
    busy.value = action.id;
    error.value = "";
    controller = new AbortController();
    try {
      if (
        action.confirm &&
        !(await sol.ui.confirm({ title: action.label, message: action.confirm }))
      ) {
        output.value = "已取消";
        return;
      }
      const result = await action.execute();
      output.value = JSON.stringify(result ?? { ok: true }, null, 2);
      note(action.id, { ok: true });
    } catch (cause) {
      error.value = cause instanceof SolError ? `${cause.code}: ${cause.message}` : String(cause);
      note(action.id, { ok: false });
    } finally {
      busy.value = "";
      controller = undefined;
    }
  }
  async function selectFiles(directory: boolean, outputDirectory = false) {
    await run({
      id: "files.select",
      label: "选择路径",
      execute: async () => {
        const chosen = await sol.files.select(
          { mode: directory ? "directory" : "file", multiple: !directory, access: "read-write" },
          options(),
        );
        if (outputDirectory) destination.value = chosen[0] ?? null;
        else paths.value = chosen;
        return chosen;
      },
    });
  }
  void sol.commands
    .ready()
    .then(() => note("commands.ready"))
    .catch((cause) => {
      error.value = String(cause);
    });
  return {
    context,
    hostInfo,
    capabilities,
    output,
    error,
    busy,
    events,
    imageId,
    preview,
    paths,
    destination,
    clipboard,
    history,
    processes,
    sources,
    selection,
    recording,
    scroll,
    form,
    devices,
    actions,
    run,
    selectFiles,
    systemAction,
    cancel: () => controller?.abort(),
    hideSubInput: () =>
      run({ id: "ui.setSubInput", label: "隐藏输入框", execute: () => sol.ui.setSubInput(null) }),
  };
}
