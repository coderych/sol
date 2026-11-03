# @sol/sdk

框架无关的插件桥。先注册 action handler / 生命周期，再调用 sol.commands.ready()。业务能力请求必须传入该次调用的 invocationId。

SDK SemVer 与宿主版本无需完全相同；以 apiVersion（当前 1）判断协议兼容。ready 上报 apiVersion / sdkVersion；旧版无版本握手兼容 API 1。插件可通过单一 sol.plugin.json 的 minHostVersion 声明宿主最低 SemVer，并通过 host.getCapabilities 探测可选能力，不支持时降级或提示升级。

配置及命令参数 / 结果 schema 内联到 sol.plugin.json。动作成功后默认隐藏，afterSuccess: keep 可保留；程序调用不应用该策略。

构建 `vp pack`；测试 `vp test`。完整契约见 [插件系统与 SDK](../../docs/04-插件系统与SDK.md)，可运行示例见 [Demo](../../plugins/README.md)。
