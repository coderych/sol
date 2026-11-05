# 端到端测试

两套测试使用真实 Vue 页面。浏览器测试在 Tauri IPC 边界提供可控宿主，用于可重复的 UI 和异常流程；原生测试启动真实 Tauri 程序，通过 WebView2 CDP 操作页面，连接真实 Rust、SQLite 和 Windows 系统能力。

根 `tests` 是私有 workspace 包 `@sol/tests`，独立管理 Playwright 依赖、配置与类型检查。测试位于 `tests/e2e/`，桌面应用保留自身的构建和单元测试配置。`vp test` 与递归单元测试命令不运行 e2e，整机测试使用下面的独立命令。

## 运行

```bash
vp install
vp -C packages/core pack
vp run test:e2e
vp run test:e2e:native
vp run test:e2e:all
```

Windows 浏览器测试默认使用已安装的 Microsoft Edge。其他平台先运行 `vp -C tests exec playwright install chromium`；Linux CI 使用 `playwright install --with-deps chromium`。可以通过 `PLAYWRIGHT_CHANNEL` 选择其他已安装的浏览器。

```powershell
$env:PLAYWRIGHT_CHANNEL = 'chrome'
vp run test:e2e
```

`vp -C tests run test:e2e:ui` 打开 Playwright 交互测试界面，`vp -C tests run typecheck` 单独检查测试类型。浏览器服务固定使用 `127.0.0.1:1421`，每次自动启动和关闭，避免连接日常开发服务。端到端任务关闭 Vite Task 缓存，每次调用都会实际执行。

## 覆盖范围

| 流程                                   | 浏览器测试                                                                           | Windows 原生测试                                              |
| -------------------------------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------- |
| 应用、文件、目录、拼音、大小写搜索     | 匹配结果和分组                                                                       | 真实快捷方式和扫描目录，排除 `node_modules`                   |
| 方向键、Enter、Alt 数字、Tab、Esc、IME | 选择、执行、补全、清空、组合输入保护                                                 | 系统全局快捷键唤起隐藏窗口                                    |
| 结果菜单和最近使用                     | 复制路径、显示位置、固定、取消固定、删除记录、展开分组                               | 启动临时应用、打开测试文件、SQLite 使用记录及固定记录重启恢复 |
| 内容输入                               | 短文本、超过 30 字的胶囊、完整 URL、文件授权、图片资产释放、读取失败                 | 真实剪贴板粘贴、路径复制和完整多行文本复制                    |
| 设置                                   | 导航、搜索过滤、主题、语言、动画、提示、扫描目录、重置确认、保存失败和 revision 冲突 | 真实配置写盘和重启恢复，拒绝过期 revision                     |
| 快捷中心                               | 主快捷键录制/取消/冲突、动作增删、目标搜索、启用状态                                 | 录制真实组合键，系统唤起窗口并带入查询                        |
| 窗口迁移                               | 返回设置后保留搜索查询                                                               | 独立设置窗口与主窗口同步、收回                                |
| 诊断和权限                             | 宿主信息、导出成功与失败、搜索和启动错误恢复                                         | 真实诊断文件生成，拒绝扫描范围外的文件打开                    |

原生自动化目前只支持 Windows。macOS/Linux 原生窗口、托盘菜单、多显示器、跨应用 IME 和性能预算仍需对应平台实测。

## 数据和产物

原生测试使用 Cargo `e2e` profile，程序位于 `apps/desktop/src-tauri/target/e2e/app.exe`，可以与日常 `target/debug/app.exe` 并存。测试只在调试构建中通过 `SOL_E2E_DATA_DIR` 指定 `sol-e2e-*` 临时目录；发布构建继续使用用户的 `.sol`。

每个原生用例创建独立配置、数据库、文件目录、开始菜单快捷方式和一个无窗口测试程序。启动或打开这个测试程序后，断言其生成的标记文件。测试保持现有开机自启注册状态，使用独立全局快捷键；剪贴板用例保存并恢复原有格式数据。完成后关闭测试进程并清理临时目录，诊断导出文件也会删除。

浏览器 HTML 报告和失败截图、trace 分别位于 `tests/playwright-report/browser/` 与 `tests/test-results/browser/`。原生报告、失败宿主日志和截图位于对应的 `native/` 目录。目录均已忽略提交，GitHub Actions 会在失败时上传报告。
