# Tauri 2

使用 WebView 渲染界面、Rust 提供桌面能力。以下为宿主工程片段；插件权限与 SDK 契约见 [04](../04-插件系统与SDK.md)。

## 准备桌面环境

Source: [Prerequisites](https://v2.tauri.app/start/prerequisites/)

Windows 安装 C++ Build Tools 的桌面 C++ 工作负载、Windows SDK、WebView2 与 Rust MSVC 工具链；macOS 准备 Xcode Command Line Tools 与 Rust；Linux 按发行版安装 WebKitGTK/GTK 等依赖。

```bash
rustc --version
cargo --version
rustup show
```

## 为生成的 Vue 工程初始化 Tauri

Source: [Create a Project](https://v2.tauri.app/start/create-project/)

Tauri 可加入已有前端工程：JS CLI/API 与 Rust 工程分别管理，init 生成 src-tauri 及基础配置。Sol 先通过 vp create 生成 apps/desktop，再在该目录用 vp 安装 JS 依赖并初始化；已有 src-tauri 时修改真实生成结果，不重复初始化或手写骨架。

```bash
vp add -D @tauri-apps/cli@^2
vp add @tauri-apps/api@^2
vp exec tauri init
```

## 配置开发地址与窗口

Source: [Configuration](https://v2.tauri.app/reference/config/)、[Vite Setup](https://v2.tauri.app/start/frontend/vite/)

向生成的 src-tauri/tauri.conf.json 合并片段，保留真实 identifier、产品与 bundle 配置。Vite 配置使用 127.0.0.1:1420 和 strictPort。

```json
{
  "build": {
    "beforeDevCommand": "vp dev",
    "devUrl": "http://127.0.0.1:1420",
    "beforeBuildCommand": "vp run build",
    "frontendDist": "../dist"
  },
  "app": {
    "macOSPrivateApi": true,
    "windows": [
      {
        "label": "main",
        "title": "Sol",
        "width": 720,
        "height": 56,
        "visible": true,
        "decorations": false,
        "transparent": true,
        "shadow": false,
        "alwaysOnTop": false,
        "skipTaskbar": true
      }
    ],
    "security": { "capabilities": ["host"] }
  }
}
```

窗口尺寸是接入示例；先保持可见，快捷键/托盘可恢复后再采用隐藏启动。build 脚本运行 vp build，beforeDevCommand 不能再次启动 Tauri。frontendDist 相对配置文件，指向 desktop/dist；CSP 按实际资源设置，参见 [CSP](https://v2.tauri.app/security/csp/)。

项目窗口关闭系统阴影，前端绘制完整 1px 外边框。搜索框使用收起 28px、展开 14px 圆角，设置和插件外壳使用 12px 圆角。搜索窗口高度包含浏览器实际边框和分隔线宽度，并按 DPI 对齐物理像素；插件内容 WebView 左右和底部保留 2px 内距供外壳绘制边框。Windows 插件窗口通过 `CreateRoundRectRgn` 与 `SetWindowRgn` 配置按 DPI 缩放的原生区域，尺寸和缩放变化时更新，最大化时清除区域；内容 WebView 采用视口坐标裁切底角。

## 注册 Rust 命令并调用

Source: [Calling Rust](https://v2.tauri.app/develop/calling-rust/)

Rust 函数通过 command 宏声明并由 invoke_handler 注册，前端 invoke 返回 Promise；Result 的 Ok 作为结果，Err 作为拒绝传回。参数和返回结构需要相应的 serde 支持。将命令与 handler 合入现有 lib.rs 和 Builder：

```rust
#[tauri::command]
fn platform_name() -> &'static str {
    std::env::consts::OS
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![platform_name])
        .run(tauri::generate_context!())
        .expect("无法启动 Sol");
}
```

宿主前端：

```ts
import { invoke } from "@tauri-apps/api/core";
const platform = await invoke<string>("platform_name");
```

业务参数/结果仍须运行期校验；嵌套 DTO 用 serde 显式声明 camelCase。这个连接示例不替代 Sol SDK 实现。

## 插件宿主弹出菜单

Source: [Menu](https://docs.rs/tauri/latest/tauri/menu/struct.Menu.html)、[ContextMenu](https://docs.rs/tauri/latest/tauri/menu/trait.ContextMenu.html)

插件 Header 与右键请求经 IPC 交给 Rust，在所属窗口上调用 `Menu::popup_at`。坐标为窗口客户区逻辑坐标；内容页右键需先加子 WebView 的原生位置。菜单独立于 WebView 绘制，可以越过应用窗口边界，系统负责屏幕边缘避让。

Windows 的 Tauri/muda 使用 Win32 `TrackPopupMenu`，macOS 使用 NSMenu，Linux 使用 GTK 菜单。uTools 的 Electron 菜单同样由宿主弹出，但 Electron 在 Windows 使用 Chromium Views，外观不保证与 Tauri 相同。原生菜单不使用网页主题和 shadcn 样式。

弹出 API 会跟踪到菜单关闭，需在后台发起，不能在跟踪期间持有插件生命周期锁。菜单期间保护失焦，关闭后释放且不主动恢复焦点；页面销毁或迁移时取消菜单。菜单事件需复核会话、所属窗口与调用，旧菜单完成时只能清理自身状态。实机检查应覆盖 Header/右键坐标、DPI、窗口与屏幕边缘、Esc/外部点击、运行设置、分离与收回、关闭以及外部应用焦点。

## 限制应用命令权限

Source: [Capabilities](https://v2.tauri.app/security/capabilities/)

官方区分应用自定义命令与受权限管理的入口：只注册 invoke_handler 的应用命令默认可被各窗口/WebView 调用。要按 Capability 限制它们，需在 build.rs 纳入 AppManifest，再授权给具体 WebView；多个匹配 Capability 的权限会合并。

```rust
fn main() {
    let attributes = tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&["platform_name"]),
    );
    tauri_build::try_build(attributes).expect("无法生成应用权限");
}
```

创建项目权限文件 src-tauri/capabilities/host.json；这是应用权限声明，不是替代生成器的工程骨架：

```json
{
  "identifier": "host",
  "description": "Sol 宿主入口",
  "webviews": ["main"],
  "permissions": ["allow-platform-name"]
}
```

核对实际 WebView label；上方配置只启用 host。Capability 会合并，不另保留覆盖整个窗口的宽泛权限；插件只获 plugin_bridge，再由 Rust 检查身份、会话和资源范围。

## 接入快捷键、自启与构建

Source: [Global Shortcut](https://v2.tauri.app/plugin/global-shortcut/)、[Autostart](https://v2.tauri.app/plugin/autostart/)

在 apps/desktop 执行，核对生成的依赖、Rust 初始化与授权：

```bash
vp exec tauri add global-shortcut
vp exec tauri add autostart
vp exec tauri dev
vp exec tauri build
```

[托盘](https://v2.tauri.app/learn/system-tray/)在 Rust tauri 依赖启用 tray-icon。窗口焦点、失焦隐藏、多屏与关闭开发服务器后的安装运行需真实验证；原生服务接入见 [07](../07-技术栈使用指南.md#33-原生服务与能力状态)。
