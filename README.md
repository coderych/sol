# Sol

Sol 是本地桌面效率启动器，通过全局快捷键唤起，搜索并打开应用、文件和目录。桌面宿主采用 Tauri 2 + Rust，界面采用 Vue 3 + Vite+ + Tailwind CSS 4 + shadcn-vue。

项目已包含 M1 启动器、M2 插件系统和 M3 账号同步。桌面端内置 Sol Supabase 同步服务配置，可在「设置 → 账号与同步」通过 GitHub OAuth（PKCE）登录。阶段范围见 [路线图](./docs/08-路线图与里程碑.md)；产品行为、架构与验收要求见 [开发文档](./docs/README.md)。

插件契约当前为宿主 SDK `0.1.0`：清单以 `engines.sol: "^0.1.0"` 作为唯一兼容门禁，顶层 `languages` + `t:` 提供元数据与指令名国际化，不再携带 `schemaVersion`/`apiVersion`/`settingsVersion`/`minHostVersion`。`host.getInfo()` 返回 `sdkVersion` 与 `locale`，插件页面可通过 `host.onLocaleChange` 跟随语言切换；`http.stream` 提供 SSE 流式 HTTP（仅页面会话，增量事件配合最终全文对账）。

## 工作区

- `apps/desktop`：Vue 界面、Tauri Rust 宿主与原生平台适配。
- `packages/core`：公共契约、schema 与纯搜索函数。
- `packages/sdk`：框架无关的插件 SDK，导出 `host`、`commands`、`lifecycle`、`ui`、`window`、`settings`、`storage`、`files`、`developer`、`notification`、`icons`、`assets`、`clipboard`、`network`、`http`、`process`、`workspace`、`system`、`ocr`、`log`、`screen`、`input`、`schedule`、`search`。
- `packages/ui`：共享基础组件、设计令牌和滚动区域。
- `plugins`：16 个官方插件（截图、录屏、文本编辑器、Markdown 笔记、计算稿纸、项目管理、网页快开、备忘快贴、编码小助手、剪贴板历史、网页搜索、翻译、进程管理、本机 IP、开发者工具、SDK 示例）。
- `tests`：私有测试包 `@sol/tests`，管理端到端测试、宿主 fixtures 和 Playwright 配置。
- `supabase`：账号同步的 Postgres 建库与 RLS/RPC 迁移（[20261215000000_sol_supabase_sync.sql](./supabase/migrations/20261215000000_sol_supabase_sync.sql)）及本地栈配置（[config.toml](./supabase/config.toml)）。
- `docs`：需求、架构、设计、开发规范与实施记录。

## 官方插件

官方插件随安装包内置于官方市场，安装后可从主搜索框按关键词、名称或内容规则调用：

| 插件          | 插件 ID                   | 主搜索调用                                                          | 说明                                                                                                                       |
| ------------- | ------------------------- | ------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| 截图          | `com.sol.screenshot`      | `截图` / `screenshot` / `截图历史`                                  | 冻结选区、窗口吸附、标注与马赛克、序号、本地 OCR、置顶贴图、导出与剪贴板复制                                               |
| 录屏          | `com.sol.screen-recorder` | `录屏` / `screen-record` / `gif` / `录屏历史`                       | 区域/窗口/全屏录制，支持 MP4 (H.264) 与 GIF、系统声音与麦克风采集、回放与导出                                              |
| 文本编辑器    | `com.sol.text-editor`     | `text` / `editor` / `json` / `sql` / `yaml` / `diff` 或粘贴 `{`/`[` | 多格式代码与文本编辑器：JSON/YAML/SQL/XML/HTML/JS/TS/CSS/TOML/Shell 高亮、格式化、校验、JSONPath、格式互转与 Diff 对比     |
| Markdown 笔记 | `com.sol.markdown`        | `md` / `markdown` / `笔记` / `打开文件夹`                           | 内置笔记库（多级分组、拖动整理、名称可留空）与多文件夹工作区；VS Code 式标签与右键菜单；所见即所得连续编辑、表格编辑与对齐 |
| 计算稿纸      | `com.sol.calc-pad`        | `计算` / `calc` / `=`                                               | 自由文本分栏稿纸：变量、百分比、函数、中文单位、汇总与多页自动保存；`= 1+2*3` 直接计算并复制                               |
| 项目管理      | `com.sol.projects`        | `项目` / `project` / `vsc` / `vscode` / `idea` / `ij` / `intellij`  | 搜索 VS Code、VS Code Insiders 与 IntelliJ IDEA 最近工作区，默认新窗口打开（可配置复用窗口）                               |
| 网页快开      | `com.sol.web-launcher`    | 网站名称                                                            | 在设置中添加名称与网址，自动获取站点图标，回车后用默认浏览器打开                                                           |
| 备忘快贴      | `com.sol.snippets`        | `备忘` / `snippet`                                                  | 收藏文本、代码与剪贴板图片，列表或搜索框回车一键回贴                                                                       |
| 编码小助手    | `com.sol.dev-utils`       | `时间戳`、`b64`、`url`、`md5`、`sha256`、`uuid` 等                  | 拆成独立指令，结果复制并预览                                                                                               |
| 剪贴板历史    | `com.sol.clipboard`       | `剪贴板` / `clipboard` / `cb`                                       | 搜索、收藏与预览文本、图片、文件及目录，回车直接回贴到原应用                                                               |
| 网页搜索      | `com.sol.search`          | `google` / `bing` / `baidu` / `ddg` 或任意文本                      | 调用 Google、必应、百度或 DuckDuckGo 在默认浏览器检索                                                                      |
| 翻译          | `com.sol.translate`       | `翻译` / `fy` / `translate` 或任意文本                              | 多供应商接口配置（OpenAI 兼容 / Anthropic 等）流式翻译与一键复制                                                           |
| 进程管理      | `com.sol.kill`            | `进程` / `process` / `kill`                                         | 按名称、PID 或端口筛选并结束进程，失败时提供手动命令                                                                       |
| 本机 IP       | `com.sol.ip`              | `ip` / `本机 IP`                                                    | 复制本机 IPv4/IPv6 地址到剪贴板并提示                                                                                      |
| 开发者工具    | `com.sol.developer-tools` | `插件开发` / `开发者工具` / `developer`                             | 创建多框架插件工程、HMR 实时预览、清单校验与打包发布                                                                       |
| SDK 示例      | `com.sol.sdk-demo`        | `sdk` / `demo`                                                      | 展示 `script`/`ui` 指令、窗口 Chrome 组合、权限、IPC 与子调用演示                                                          |

插件打开后，Header 的名称、标题与图标跟随实际命中的指令（静态指令名、动态指令配置项名与站点/编辑器图标），而不是固定显示插件名；窗口尺寸也会以插件通过 `ui.setWindowSize` 声明的值为准。

## 开发

```bash
vp install
vp -C packages/core pack
vp -C packages/sdk pack
vp run dev             # Tauri 桌面开发
vp -C apps/desktop dev # 前端开发服务
vp run plugin:package              # 构建并打包全部官方插件的当前版本
vp run plugin:package -- clipboard # 只构建并打包指定插件
```

公共包从 `@sol/core`、`@sol/sdk`、`@sol/ui` 根入口消费；共享样式使用 `@sol/ui/styles.css`。JavaScript 依赖通过 `vp add/install` 管理。

## 检查

```bash
vp check
vp test
vp run ready
```

端到端测试见 [e2e 说明](./tests/e2e/README.md)：

```bash
vp run test:e2e        # 浏览器 UI 流程
vp run test:e2e:native # Windows 真实 Tauri / WebView2 流程，自动构建独立测试程序
vp run test:e2e:all    # 依次运行两套测试
```

Windows 桌面开发需要 Rust MSVC 工具链和 WebView2。平台支持以实施记录中的真实验收结果为准。
