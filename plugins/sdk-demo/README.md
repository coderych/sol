# SDK 能力演示

Sol 内置插件 `com.sol.sdk-demo` 演示当前公开 SDK 方法。搜索 `sdk` 打开主页面；`sdk-echo`（脚本演示）运行 QuickJS 脚本，`sdk-child`（子调用演示）打开独立页面；`sdk-window-*` 展示宿主 Header、系统按钮、自定义 Header 和悬浮窗口组合。更多菜单、Esc、分离、输入、主题和事件由宿主提供。

清单版本为 `0.1.0`，使用 `engines: { "sol": "^0.1.0" }` 与顶层 `languages`（中英文元数据、指令名和窗口标题通过 `t:` 引用），不再包含 `schemaVersion`、`apiVersion`、`settingsVersion` 或 `minHostVersion`。演示页面可通过 `host.getInfo().sdkVersion` 读取宿主桥接协议版本，并用 `host.onLocaleChange` 跟随宿主语言切换；`http.stream` 已实现，演示提供流式入口展示增量事件与最终对账，`http.request` 用于完整响应。

独立安装包位于 `artifacts/sdk-demo-0.1.0.zip`，在“设置 → 插件管理 → 安装插件包”选择它。包使用 `com.example.sdk-demo` 身份，安装时按需授权。`developer:manage` 仅由随应用分发的官方插件获得，独立包的开发 API 会显示权限拒绝；完整开发演示使用内置版本。

```sh
vp install
vp -C plugins/sdk-demo run build
vp -C plugins/sdk-demo run typecheck
vp -C plugins/sdk-demo test
```

构建同时生成 UI、设置入口、窗口组合入口、自包含脚本、ZIP 和 SHA-256。源码入口：`src/demo.ts` 汇集各能力操作和订阅，`src/actions.ts` 演示 script 注册与握手，`src/App.vue` 展示输入、结果和事件，`src/windows/WindowsApp.vue` 展示窗口状态与操作。覆盖检查把所有演示入口与 SDK 实际导出比较，新增 SDK 方法时会提示补齐。

页面按分类展示参数和能力。宽窗口中执行结果位于右侧，窄窗口中依次排列；“返回值”“事件”“状态”分别查看调用结果、订阅记录与上下文及窗口状态。内容和结果区均使用组件滚动条。

使用顺序：

1. 查询宿主信息和能力状态；缺少授权或平台支持时，页面显示 SDK 错误码。
2. 文件能力先选择文件或目录；选择单文件时相对路径留空，写入与新工程创建需确认。开发工程先构建，再选择工程根目录校验、导入、重载或打包。
3. 剪贴板历史先读取并选中一项；回贴使用唤起 Sol 前的目标窗口。删除、进程结束、锁屏、睡眠和清空回收站都由用户点击并确认。
4. 窗口栏勾选 Esc 开关后点击“应用 Esc 开关”。默认 Esc 返回，禁用后仍可使用宿主关闭按钮。搜索 `sdk-window-host`、`sdk-window-system`、`sdk-window-custom`、`sdk-window-float` 可分别查看宿主 Header、系统按钮、自定义 Header 和悬浮卡片组合。

页面初始化只进行 ready 握手和注册订阅。密钥不回显，日志只记录演示元数据；退出会释放订阅、预览 URL 和额外保留的资产引用。
