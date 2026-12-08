# Sol

Sol 是本地桌面效率启动器，通过全局快捷键唤起，搜索并打开应用、文件和目录。桌面宿主采用 Tauri 2 + Rust，界面采用 Vue 3 + Vite+ + Tailwind CSS 4 + shadcn-vue。

项目已包含 M1 启动器、M2 插件系统和 M3 账号同步。桌面端内置 Sol 同步服务的连接信息，可在「设置 → 账号与同步」登录。阶段范围见 [路线图](./docs/08-路线图与里程碑.md)；产品行为、架构与验收要求见 [开发文档](./docs/README.md)。

插件契约当前为宿主 SDK `0.1.0`：清单以 `engines.sol: "^0.1.0"` 作为唯一兼容门禁，顶层 `languages` + `t:` 提供元数据与指令名国际化，不再携带 `schemaVersion`/`apiVersion`/`settingsVersion`/`minHostVersion`。`host.getInfo()` 返回 `sdkVersion` 与 `locale`，插件页面可通过 `host.onLocaleChange` 跟随语言切换；`http.stream` 提供 SSE 流式 HTTP（仅页面会话，增量事件配合最终全文对账）。

## 工作区

- `apps/desktop`：Vue 界面、Tauri Rust 宿主与原生平台适配。
- `packages/core`：公共契约、schema 与纯搜索函数。
- `packages/sdk`：框架无关的插件 SDK，提供生命周期、配置、文件、剪贴板、网络、最近工作区和媒体等能力 API。
- `packages/ui`：共享基础组件、设计令牌和滚动区域。
- `plugins`：SDK 示例，以及本机 IP、剪贴板历史、网页搜索、进程管理、翻译、开发者工具，和网页快开、备忘快贴、编码小助手、JSON 编辑器、计算稿纸、项目管理插件。
- `tests`：私有测试包 `@sol/tests`，管理端到端测试、宿主 fixtures 和 Playwright 配置。
- `server`：账号同步的 Supabase 建库 SQL、插件包校验函数及验收脚本，见 [部署与验证](./server/README.md)。
- `docs`：需求、架构、设计、开发规范与实施记录。

## 效率插件

官方插件都提供插件设置入口，安装后可从主搜索框按关键词或名称调用：

| 插件          | 主搜索调用                                                         | 说明                                                                                                                                                                                      |
| ------------- | ------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 网页快开      | 网站名称                                                           | 在设置中添加名称与网址，自动获取站点图标，回车后用默认浏览器打开                                                                                                                          |
| 备忘快贴      | `备忘` / `snippet`                                                 | 收藏文本、代码与剪贴板图片，列表或搜索框回车一键回贴                                                                                                                                      |
| 编码小助手    | `时间戳`、`b64`、`url`、`md5`、`sha256`、`uuid` 等                 | 拆成独立指令，结果复制并预览                                                                                                                                                              |
| JSON 编辑器   | `json` 或直接粘贴 `{` / `[`                                        | 格式化、压缩、语法错误行列提示、草稿保存                                                                                                                                                  |
| 计算稿纸      | `计算` / `=`                                                       | 逐行四则运算、历史记录、自动保存；`= 1+2*3` 直接计算并复制                                                                                                                                |
| 项目管理      | `项目` / `project` / `vsc` / `vscode` / `idea` / `ij` / `intellij` | 按来源搜索 VS Code、VS Code Insiders 与 IDEA 最近项目，默认在编辑器新窗口打开（可在设置中改为复用窗口），窗口高度按实测内容贴合，搜索结果变化时同步收缩                                   |
| Markdown 笔记 | `md` / `markdown` / `笔记` / `打开文件夹`                          | 内置笔记库（多级分组、拖动整理、名称可留空）与多文件夹工作区；VSCode 式标签与右键菜单；MarkText 同款单文档连续编辑（原生撤销/输入法、行内标记随光标、行首快捷转换、表格单元格编辑与对齐） |

插件打开后，Header 的名称、标题与图标跟随实际命中的指令（静态指令名、动态指令配置项名与站点/编辑器图标），而不是固定显示插件名；窗口尺寸也会以插件通过 `ui.setWindowSize` 声明的值为准。

## 开发

```bash
vp install
vp -C packages/core pack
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
