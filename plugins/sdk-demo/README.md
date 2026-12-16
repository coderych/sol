# SDK 能力演示

Sol 内置插件 `com.sol.sdk-demo` 演示当前公开 SDK 方法。搜索 `sdk` 打开主页面；`sdk-echo`（脚本演示）运行 QuickJS 脚本，`sdk-child`（子调用演示）打开独立页面；`sdk-window-*` 展示宿主 Header、系统按钮、自定义 Header 和悬浮窗口组合。更多菜单、Esc、分离、输入、主题和事件由宿主提供。

清单版本为 `0.1.0`，使用 `engines: { "sol": "^0.1.0" }` 与顶层 `languages`（中英文元数据、指令名、窗口标题与设置文案通过 `t:` 引用，并包含内联多语言对象示例），不再包含 `schemaVersion`、`apiVersion`、`settingsVersion` 或 `minHostVersion`。`settingsSchema` 完整演示全部 8 种字段类型（`input`、`password`、`boolean`、`select`、`integer`、`number`、`object`、`list`）、`inline` / `vertical` 布局、12 列 `span` 栅格（12 / 6+6 / 4+4+4 / 8+4）、`hidden` 隐藏字段、`description` 提示气泡、校验约束、多级嵌套对象与嵌套凭据，以及 `list` 的紧凑表格模式与卡片模式（含列表项凭据）。演示页面可通过 `host.getInfo().sdkVersion` 读取宿主桥接协议版本，并用 `host.onLocaleChange` 跟随宿主语言切换；`http.stream` 已实现，演示提供流式入口展示增量事件与最终对账，`http.request` 用于完整响应。

独立安装包位于 `artifacts/sdk-demo-0.1.0.zip`，在“设置 → 插件管理 → 安装插件包”选择它。包使用 `com.example.sdk-demo` 身份，安装时按需授权。

```sh
vp install
vp -C plugins/sdk-demo run build
vp -C plugins/sdk-demo run typecheck
vp -C plugins/sdk-demo test
```

构建同时生成 UI、设置入口、自包含脚本、ZIP 和 SHA-256。全部 ui 指令共享 `dist/index.html` 单一入口：`src/App.vue` 按进入指令的 `commandCode` 用 `v-if` 路由到各场景实验室视图（`src/views/OverviewView.vue`、`FilesLabView.vue`、`MediaLabView.vue`、`AutomationLabView.vue`、`ClipboardLabView.vue`、`NetSysLabView.vue`、`DevLabView.vue`、`ChildView.vue`、`WindowsView.vue`），共享运行态与 SDK 覆盖清单由 `src/composables/use-lab-runtime.ts` 提供；`settings.html`（`src/settings.ts` / `src/views/SettingsView.vue`）提供独立自定义设置入口；`src/actions.ts` 演示 script 注册与握手。覆盖检查把所有演示入口与 SDK 实际导出比较，新增 SDK 方法时会提示补齐。

页面按分类展示参数和能力。宽窗口中执行结果位于右侧，窄窗口中依次排列；“返回值”“事件”“状态”分别查看调用结果、订阅记录与上下文及窗口状态。内容和结果区均使用组件滚动条。

使用顺序：

1. 查询宿主信息和能力状态；缺少授权或平台支持时，页面显示 SDK 错误码。
2. 文件能力先选择文件或目录；选择单文件时相对路径留空，写入操作需确认。
3. 剪贴板历史先读取并选中一项；回贴使用唤起 Sol 前的目标窗口。删除、进程结束、锁屏、睡眠和清空回收站都由用户点击并确认。
4. 窗口栏勾选 Esc 开关后点击“应用 Esc 开关”。默认 Esc 返回，禁用后仍可使用宿主关闭按钮。搜索 `sdk-window-host`、`sdk-window-system`、`sdk-window-custom`、`sdk-window-float` 可分别查看宿主 Header、系统按钮、自定义 Header 和悬浮卡片组合。

页面初始化只进行 ready 握手和注册订阅。密钥不回显，日志只记录演示元数据；退出会释放订阅、预览 URL 和额外保留的资产引用。
