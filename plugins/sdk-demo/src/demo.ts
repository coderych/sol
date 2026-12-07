import { onBeforeUnmount, reactive, ref, shallowRef } from "vue";
import {
  sol,
  SolError,
  type AssetUrl,
  type CallOptions,
  type ClipboardContent,
  type ClipboardHistoryItem,
  type InvocationContext,
  type PathItem,
  type PluginWindowState,
  type ProcessEntry,
} from "@sol/sdk";

export const eventMethods = [
  "host.onThemeChange",
  "host.onLocaleChange",
  "lifecycle.onEnter",
  "lifecycle.onShow",
  "lifecycle.onHide",
  "lifecycle.onDetached",
  "lifecycle.onAttached",
  "lifecycle.onLeave",
  "lifecycle.onDispose",
  "ui.onSubInput",
  "ui.onHeaderKey",
  "ui.onDefaultAction",
  "settings.onChange",
  "clipboard.onChange",
  "clipboard.history.onChange",
  "window.onStateChange",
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
  const windowState = ref<PluginWindowState | null>(null);
  const form = reactive({
    text: "Hello from Sol SDK",
    secret: "",
    httpUrl: "https://httpbin.org/get",
    feature: "files:read",
    relativePath: "sol-sdk-demo.txt",
    historyId: "",
    processIndex: "",
    projectId: "com.example.demo-project",
    template: "mixed",
    registeredId: "",
  });
  let currentUrl: AssetUrl | null = null;
  let windowTall = false;
  const retained = new Set<string>();
  let controller: AbortController | undefined;
  const note = (name: string, data?: unknown) => {
    events.value.unshift(
      `${new Date().toLocaleTimeString()} ${name}${data === undefined ? "" : ": " + JSON.stringify(data)}`,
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
  const asset = () => required(imageId.value, "先创建图片或选择图片输入。");
  const root = () => required(paths.value[0], "先选择文件或目录。").pathToken;
  const rootPath = () => required(paths.value[0], "先选择工程目录。").displayPath;
  const historyItem = () =>
    required(
      history.value.find((item) => item.id === form.historyId),
      "先读取历史并选择一项。",
    );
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
    sol.lifecycle.onShow(() => note("lifecycle.onShow")),
    sol.lifecycle.onHide(() => note("lifecycle.onHide")),
    sol.lifecycle.onDetached(() => note("lifecycle.onDetached")),
    sol.lifecycle.onAttached(() => note("lifecycle.onAttached")),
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
    sol.host.onLocaleChange((locale) => note("host.onLocaleChange", locale)),
    sol.ui.onSubInput((event) => {
      form.text = event.value;
      note("ui.onSubInput", event);
    }),
    sol.ui.onHeaderKey((event) => note("ui.onHeaderKey", event)),
    sol.ui.onDefaultAction((event) =>
      note("ui.onDefaultAction", {
        action: event.action,
        source: event.source,
        defaultPrevented: event.defaultPrevented,
      }),
    ),
    sol.settings.onChange((snapshot) => note("settings.onChange", { revision: snapshot.revision })),
    sol.clipboard.onChange(() => note("clipboard.onChange")),
    sol.clipboard.history.onChange(() => note("clipboard.history.onChange")),
  ];
  onBeforeUnmount(() => {
    clean();
    for (const unsubscribe of unsubscribers) unsubscribe();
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
          "process:terminate",
          "system:lock",
          "system:sleep",
          "system:empty-recycle-bin",
          "system:open-url",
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
      id: "ui.setWindowSize",
      label: "切换插件窗口高度",
      execute: () => {
        windowTall = !windowTall;
        return sol.ui.setWindowSize({ height: windowTall ? 620 : 520 });
      },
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
      label: "切换窗口固定",
      execute: async () => {
        const current = await sol.window.getState();
        windowState.value = current;
        return sol.window.setAlwaysOnTop(!current.alwaysOnTop);
      },
    },
    {
      id: "window.getState",
      label: "读取窗口状态",
      execute: async () => (windowState.value = await sol.window.getState()),
    },
    {
      id: "window.minimize",
      label: "最小化窗口",
      execute: () => sol.window.minimize(),
    },
    {
      id: "window.maximize",
      label: "最大化窗口",
      execute: () => sol.window.maximize(),
    },
    {
      id: "window.unmaximize",
      label: "还原窗口",
      execute: () => sol.window.unmaximize(),
    },
    {
      id: "window.setFullscreen",
      label: "切换全屏",
      execute: async () => {
        const current = await sol.window.getState();
        return sol.window.setFullscreen(!current.fullscreen);
      },
    },
    {
      id: "window.setResizable",
      label: "切换可缩放",
      execute: async () => {
        const current = await sol.window.getState();
        return sol.window.setResizable(!current.resizable);
      },
    },
    {
      id: "window.startDragging",
      label: "开始拖动窗口",
      execute: () => sol.window.startDragging(),
    },
    {
      id: "window.setBounds",
      label: "设置窗口边界",
      execute: () => sol.window.setBounds({ x: 40, y: 40, width: 720, height: 520 }),
    },
    {
      id: "window.setTitle",
      label: "修改窗口标题",
      execute: () => sol.window.setTitle(form.text),
    },
    {
      id: "window.setHeader",
      label: "切换宿主 Header",
      execute: async () => {
        const current = await sol.window.getState();
        return sol.window.setHeader({ visible: current.header === "none" });
      },
    },
    {
      id: "window.setEscapeEnabled",
      label: "切换 Esc 行为",
      execute: async () => {
        const current = await sol.window.getState();
        return sol.window.setEscapeEnabled(!current.escapeEnabled);
      },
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
      id: "storage.fileWrite",
      label: "写入私有文件",
      execute: () => sol.storage.fileWrite("demo/files/note.txt", form.text),
    },
    {
      id: "storage.fileRead",
      label: "读取私有文件",
      execute: () => sol.storage.fileRead("demo/files/note.txt"),
    },
    {
      id: "storage.fileList",
      label: "列出私有文件",
      execute: () => sol.storage.fileList("demo/"),
    },
    {
      id: "storage.fileRemove",
      label: "删除私有文件",
      confirm: "删除本插件私有文件区中的演示文件。",
      execute: () => sol.storage.fileRemove("demo/files/note.txt"),
    },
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
      id: "files.list",
      label: "列出获选目录",
      execute: () => sol.files.list(root(), "", options()),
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
      id: "files.remove",
      label: "删除相对路径文件",
      confirm: "删除所选目录内的相对路径文件，不可恢复。",
      execute: () => sol.files.remove(root(), form.relativePath, options()),
    },
    {
      id: "files.reveal",
      label: "在文件管理器显示",
      execute: () => sol.files.reveal(root(), options()),
    },
    {
      id: "process.exec",
      label: "执行 shell 命令",
      confirm: "在所选目录内执行一条 shell 命令（echo sol-demo）。",
      execute: () => sol.process.exec({ token: root(), command: "echo sol-demo" }, options()),
    },
    {
      id: "developer.createProject",
      label: "创建插件工程",
      confirm: "在所选目录下按插件 ID 创建示例插件工程。",
      execute: () =>
        sol.developer.createProject(
          {
            parent: rootPath(),
            id: form.projectId,
            name: "SDK 示例工程",
            description: form.text,
            kind: form.template as "ui" | "script" | "mixed",
            language: "ts",
            framework: form.template === "script" ? "base" : "vue",
            icon: "default",
          },
          options(),
        ),
    },
    {
      id: "developer.projectInfo",
      label: "读取工程信息",
      execute: () => sol.developer.projectInfo(rootPath(), options()),
    },
    {
      id: "developer.updateProject",
      label: "更新工程描述",
      execute: () => sol.developer.updateProject(rootPath(), { description: form.text }, options()),
    },
    {
      id: "developer.validate",
      label: "校验构建产物",
      execute: () => sol.developer.validate(rootPath(), options()),
    },
    {
      id: "developer.register",
      label: "注册开发预览",
      confirm: "把所选工程注册到本机 Sol 预览。",
      execute: async () =>
        (form.registeredId = await sol.developer.register(rootPath(), null, options())),
    },
    {
      id: "developer.open",
      label: "打开开发预览",
      execute: () => sol.developer.open(required(form.registeredId, "先注册开发预览。"), options()),
    },
    {
      id: "developer.reload",
      label: "重载开发插件",
      execute: () =>
        sol.developer.reload(required(form.registeredId, "先注册开发预览。"), options()),
    },
    {
      id: "developer.stop",
      label: "停止开发预览",
      execute: () => sol.developer.stop(required(form.registeredId, "先注册开发预览。"), options()),
    },
    {
      id: "developer.package",
      label: "打包到输出目录",
      execute: () =>
        sol.developer.package(
          rootPath(),
          required(destination.value, "先选择打包输出目录。").pathToken,
          options(),
        ),
    },
    {
      id: "developer.reveal",
      label: "在文件管理器显示工程",
      execute: () => sol.developer.reveal(rootPath(), options()),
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
      id: "clipboard.pasteText",
      label: "粘贴演示文字",
      confirm: "将把上方文字写入剪贴板并粘贴到原应用。",
      execute: () => sol.clipboard.pasteText(form.text, options()),
    },
    {
      id: "clipboard.pasteImage",
      label: "粘贴当前图片",
      confirm: "将把当前图片写入剪贴板并粘贴到原应用。",
      execute: () => sol.clipboard.pasteImage(asset(), options()),
    },
    {
      id: "workspace.recent",
      label: "读取编辑器最近工作区",
      execute: () => sol.workspace.recent(options()),
    },
    {
      id: "workspace.open",
      label: "打开最近一个工作区",
      confirm: "将用对应的 VS Code 或 IDEA 打开最近工作区。",
      execute: async () => {
        const result = await sol.workspace.recent(options());
        const workspace = result.items[0];
        if (!workspace) throw new SolError("NOT_FOUND", "没有可打开的最近工作区");
        return sol.workspace.open({ source: workspace.source, path: workspace.path }, options());
      },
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
      id: "http.request",
      label: "发送 HTTP 请求",
      execute: () => sol.http.request({ url: form.httpUrl, responseType: "json" }, options()),
    },
    {
      id: "http.stream",
      label: "发送流式 HTTP 请求",
      execute: () =>
        sol.http.stream(
          { url: form.httpUrl, stream: true, responseType: "text" },
          { ...options(), onEvent: (data) => note("http-stream", data) },
        ),
    },
    {
      id: "http.getAuthStatus",
      label: "读取网络授权状态",
      execute: () => sol.http.getAuthStatus(options()),
    },
    {
      id: "http.authorize",
      label: "请求网络授权",
      execute: () => sol.http.authorize(options()),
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
      id: "system.openUrl",
      label: "用默认浏览器打开链接",
      confirm: "将在默认浏览器打开上方 HTTP 地址。",
      execute: () => sol.system.openUrl(form.httpUrl, options()),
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
      if (action.id.startsWith("window.")) {
        try {
          windowState.value = await sol.window.getState();
        } catch {
          // 关闭或最小化后状态读取失败不影响本次操作结果。
        }
      }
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
    windowState,
    form,
    actions,
    run,
    selectFiles,
    systemAction,
    cancel: () => controller?.abort(),
    hideSubInput: () =>
      run({ id: "ui.setSubInput", label: "隐藏输入框", execute: () => sol.ui.setSubInput(null) }),
  };
}
