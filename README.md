# Sol

Sol 是本地桌面效率启动器，通过全局快捷键唤起，搜索并打开应用、文件和目录。桌面宿主采用 Tauri 2 + Rust，界面采用 Vue 3 + Vite+ + Tailwind CSS 4 + shadcn-vue。

开发以 [M1 可用 MVP](./docs/08-路线图与里程碑.md) 为当前范围。插件系统与账号同步分别在 M2、M3 推进。产品行为、架构与验收要求见 [开发文档](./docs/README.md)，实际检查与未覆盖项见 [实施记录](./docs/09-实施记录.md)。

## 工作区

- `apps/desktop`：Vue 界面、Tauri Rust 宿主与原生平台适配。
- `packages/core`：公共契约、schema 与纯搜索函数。
- `packages/sdk`：SDK 公共入口，插件能力随 M2 接入。
- `packages/ui`：共享基础组件、设计令牌和滚动区域。
- `docs`：需求、架构、设计、开发规范与实施记录。

## 开发

```bash
vp install
vp -C packages/core pack
vp run dev             # 前端开发服务
vp run dev:desktop     # Tauri 桌面开发
```

公共包从 `@sol/core`、`@sol/sdk`、`@sol/ui` 根入口消费；共享样式使用 `@sol/ui/styles.css`。JavaScript 依赖通过 `vp add/install` 管理。

## 检查

```bash
vp check
vp test
vp run ready
```

Windows 桌面开发需要 Rust MSVC 工具链和 WebView2。平台支持以实施记录中的真实验收结果为准。
