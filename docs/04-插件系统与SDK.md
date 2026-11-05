# 插件系统与 SDK

插件由清单、指令、配置和资源组成。每条指令通过 `type: script | ui` 选择运行环境，同一插件可同时提供无界面操作和页面功能：

- `script` 指令声明 `runtime` 与 `handler`，在宿主创建的独立 QuickJS 进程内运行，无业务页面和 Header；返回即完成。
- `ui` 指令声明 `entry`，在受控 WebView 中运行；`presentation` 支持 embedded、detached、overlay。

插件元数据、配置、权限和分发保持统一。原生能力由 Rust 提供；ui 前端不限框架，script 不提供 DOM、Node、任意文件系统或网络访问。

## 阅读导航

- [清单与匹配](#2-清单)
- [配置与权限](#3-配置与权限)
- [会话与任务](#4-会话完成与任务)
- [开发与分发](#5-开发与分发)
- [SDK API 契约](#sdk-api)
- [SDK 类型定义](#sdk-types)
- [验收](#8-验收)

## 1. 设计边界

- 搜索阶段读取已校验的命令元数据，只产生候选；复制、网络查询、打开浏览器、结束进程、截图和录制都必须在确认之后执行。
- `script`：确认后在独立插件进程中执行 handler，无业务页面和 Header。每次顶层调用新建进程，handler 返回即完成；顶层调用成功后默认隐藏启动器，显式 `afterSuccess: "keep"` 保留启动器，失败保留并反馈。
- `ui`：建立隔离页面会话，`presentation` 为 `embedded`、`detached` 或 `overlay`。`embedded` 在主窗口内容区；`detached` 使用独立窗口与子 WebView；`overlay` 是宿主创建的覆盖层/悬浮窗口，只渲染插件提供的内容，不提供普通 Header。
- `overlay` 只对声明 `screen:capture` 或 `screen:record` 的 `ui` 指令开放，单实例、宿主可强制关闭。截图/录屏插件可以自定义选区、工具栏和控制条，但屏幕像素、目标选择、录制任务、窗口边界、DPI、焦点、Esc、超时与销毁都由宿主管理；插件不能创建任意透明窗口或后台常驻覆盖层。
- 插件只能通过框架无关的 `@sol/sdk` 请求系统能力。`ui` 指令可用 Vue、React、Svelte、原生 JavaScript 等构建本地 HTML/JS/CSS，不要求依赖 `@sol/ui`；`script` 指令只运行自包含 JS bundle，不加载 HTML/CSS。
- 官方 `ui` 指令使用 Vue 和 `@sol/ui`。第三方可自行实现内容区，但须遵循宿主 Header、主题、键盘和滚动协议。`script` 指令不绘制界面，进度、Toast、确认框等由宿主在调用场景反馈。
- 插件包不携带任意原生可执行文件，不直接获得 Node、shell、任意文件系统、数据库连接或全局窗口管理能力。`script` 运行时由宿主提供，不等同于系统 Node；`ui` 页面运行在受控 WebView。
- 账号与数据同步是宿主能力，不进入插件 SDK。插件不能读取账号身份、token 或触发云端同步；插件配置与 KV 的跨设备同步由宿主按 schema、版本与配额执行，协议见 [05](./05-数据与同步.md)。

公共类型、清单 schema 与纯搜索逻辑在 core 内分模块维护，统一从 `@sol/core` 导入；业务逻辑归属见 [02](./02-技术架构设计.md#11-业务逻辑归属)，不创建独立 `shared` 包。参数、权限、返回值与错误见本文 [SDK API 契约](#sdk-api)，完整声明见 [SDK 类型定义](#sdk-types)。

## 2. 清单

`sol.plugin.json` 描述插件元数据、配置、指令、权限与兼容边界。settingsSchema、settingsDefaults、argsSchema、resultSchema 均为内联 JSON 对象；package.json、tsconfig 仅用于开发构建。

```json
{
  "schemaVersion": 1,
  "apiVersion": 1,
  "id": "com.example.toolbox",
  "name": "工具箱",
  "version": "0.1.0",
  "description": "复制输入与查看内容",
  "icon": "assets/icon.png",
  "settingsSchema": {
    "type": "object",
    "properties": {},
    "additionalProperties": false
  },
  "settingsVersion": 1,
  "settingsDefaults": {},
  "commands": [
    {
      "code": "copy-input",
      "name": "复制输入",
      "type": "script",
      "runtime": "dist/actions.js",
      "handler": "copyInput",
      "matches": [
        {
          "type": "keyword",
          "value": "copy",
          "mode": "prefix"
        },
        {
          "type": "text",
          "minLength": 1
        }
      ],
      "afterSuccess": "hide"
    },
    {
      "code": "inspect",
      "name": "查看输入",
      "type": "ui",
      "entry": "dist/view.html",
      "presentation": "embedded",
      "detachable": true,
      "instance": "single",
      "matches": [
        {
          "type": "keyword",
          "value": "inspect",
          "mode": "exact"
        },
        {
          "type": "text",
          "minLength": 1
        }
      ]
    }
  ],
  "permissions": ["clipboard:write"]
}
```

| 字段                                                      | 约束                                                               |
| --------------------------------------------------------- | ------------------------------------------------------------------ |
| `schemaVersion` / `apiVersion`                            | 首版为 1；安装和握手均校验支持范围，不兼容时拒绝加载并提示原因     |
| `id` / `name` / `version`                                 | 稳定反向域名 ID、显示名、SemVer；同 ID 不从另一市场源静默替换      |
| `description` / `icon`                                    | 描述与真实包内图像资产；图标为相对路径                             |
| `commands[].code` / `name`                                | 插件内唯一稳定 code 与显示名，全局 ID 为 `<pluginId>:<code>`       |
| `commands[].type`                                         | 必填 `script` 或 `ui`，决定该条指令的运行环境                      |
| `commands[].icon`                                         | 可选包内资产，默认使用插件图标                                     |
| `commands[].runtime` / `handler`                          | script 必填，指向包内自包含 JS bundle 和其注册处理函数；ui 不使用  |
| `commands[].entry`                                        | ui 必填的包内 HTML 入口；script 不使用                             |
| `commands[].presentation`                                 | ui 默认 embedded，可选 detached、overlay；script 不使用            |
| `commands[].instance`                                     | ui 默认 single，embedded/detached 可选 multiple，overlay 仅 single |
| `commands[].detachable`                                   | 仅 embedded 可配置，默认 false                                     |
| `commands[].afterSuccess`                                 | 仅 script，默认 hide，可选 keep；程序调用不隐藏调用方              |
| `commands[].role`                                         | 可选 text-search，用于宿主首选文本搜索排序，不改变匹配或确认规则   |
| `commands[].matches`                                      | 可选声明式规则数组；省略时仅名称检索，不自动执行                   |
| `commands[].argsSchema` / `resultSchema`                  | 可选参数/结果 schema，公开程序调用时必须声明                       |
| `settingsSchema` / `settingsVersion` / `settingsDefaults` | 必填的普通配置 schema、版本和默认对象；无配置时提供合法空对象      |
| `settingsEntry`                                           | 可选包内设置 HTML，作为独立 ui 设置会话；与指令类型无关            |
| `permissions`                                             | 插件能力与 scope 声明；实际调用仍须授权并验证资源归属              |
| `minHostVersion`                                          | 可选最低宿主 SemVer；安装和加载均校验                              |

包内路径检查解压路径、真实路径和 MIME，禁止绝对路径、越界、包外符号链接。script runtime 不允许原生模块、外部 import 或 HTML；同一 runtime 可由多条 script 指令复用，每次调用仍使用独立进程。

### 2.1 匹配规则

`CommandDescriptor.matches` 定义宿主内置命令与插件指令的声明式匹配规则。省略时按名称检索，宿主命令声明 `accepts` 时同时校验输入类型；显式声明时只按数组中的规则匹配，空数组不产生搜索候选。规则之间为 OR 关系，同一 commandId 只保留最高分。

内容操作按输入声明规则：打开链接使用 `matches: [{ type: "text", format: "url" }]`，打开文件使用 `matches: [{ type: "file" }]`，打开文件夹使用 `matches: [{ type: "folder" }]`。一条规则中的格式、长度与正则约束必须全部满足。

名称与触发词通过 `{ type: "keyword", value, mode }` 声明。内置普通命令的名称与触发词使用 `fuzzy` 规则，评分与高亮按名称、关键词字段计算。显式声明 `matches` 时，名称须作为关键词规则列入数组才能参与检索，Tab 补全使用关键词规则的 `value`；省略 `matches` 时补全名称。纯内容规则只按输入内容匹配。

| 规则      | 字段与含义                                                                                                              |
| --------- | ----------------------------------------------------------------------------------------------------------------------- |
| `keyword` | `value` 为匹配词；`mode` 默认 exact，prefix 要求完整 query 以 value 开头，fuzzy 支持模糊与拼音匹配，regexp 使用安全正则 |
| `text`    | 可选 minLength、maxLength、regexp、regexpFlags；format 支持 url、path、email、number、ip，ip 使用真实 IPv4/IPv6 解析    |
| `image`   | 可选 mimeTypes、minWidth、maxWidth、minHeight、maxHeight                                                                |
| `file`    | 可选 extensions、minCount、maxCount；扩展名不含点，大小写不敏感                                                         |
| `folder`  | 可选 minCount、maxCount，按文件系统事实识别目录                                                                         |
| `paths`   | 混合路径输入，itemTypes 为 file/folder 数组，可限定 minCount、maxCount；每项均须满足                                    |

正则使用 Rust regex 的安全子集，注册时由宿主校验语法与表达式长度，core 在索引加载时预编译。正则匹配输入上限为 2048 字符，超限跳过正则判定，原文保持完整；通用文本匹配与 URL 解析使用完整内容。明确关键词优先于受限内容规则，受限规则优先于通用文本规则；规则基础分、字段权重与层级见 [02 搜索权重](./02-技术架构设计.md#32-匹配矩阵)。匹配阶段只解释声明式规则。

胶囊变化触发候选更新。text 优先匹配文本胶囊，无文本胶囊时匹配完整 query；file、folder 与 paths 匹配文件胶囊，纯图片只参与图片规则。可解码单图片文件转换为图片输入；混合路径保持逐项类型，解码失败保留文件输入。图片校验实际 MIME 与尺寸。

query/input 保留完整原文，不裁去触发词、空白或捕获组。规范化副本仅用于匹配，最终参数由指令自行解析。确认前不启动 script、不执行 handler 或业务网络请求；无结果时 Enter 不执行过期候选。

### 2.2 声明式动态指令

插件可从配置数组生成多个指令。清单声明可校验的模板，Rust 从指定配置数组投影元数据，不执行插件提供的命令生成代码。每个模板声明自身 `type`：script 模板提供 runtime、handler、afterSuccess；ui 模板提供 entry、presentation 与可分离/实例设置。

```json
{
  "commandTemplates": [
    {
      "code": "variant",
      "type": "script",
      "runtime": "dist/actions.js",
      "handler": "executeVariant",
      "itemsSetting": "items",
      "matches": [{ "type": "text", "minLength": 1 }],
      "afterSuccess": "hide"
    }
  ]
}
```

配置数组每项包含稳定 `id`、`name` 与可选 `matches`；宿主将模板规则和配置项规则合并为 OR 候选规则，沿用相同的规则 schema、预算和校验。宿主使用 `<pluginId>:<templateCode>:<itemId>` 生成 commandId，仅投影匹配所需元数据；业务字段留在插件配置中，`variantId` 将命中的配置项 ID 交给 handler。ui 模板的每个配置项仍映射到同一页面入口与 presentation，不能改变模板声明的指令类型或绕过权限。

命令启用/禁用统一归宿主 `commandPreferences[commandId]`；声明 `role: "text-search"` 的指令可由 `preferredTextSearchCommandId` 指定为默认文本搜索候选。默认只影响排序，仍须用户确认。改名不改变 ID；删除配置项使对应命令 ID 失效并清除候选。默认 ID 失效时提示用户并使用普通排序，不静默改选。保存配置后，Rust 原子刷新有效命令投影，core 不解释业务配置。

## 3. 配置与权限

每个插件拥有独立配置，同包的 script 与 ui 指令共用配置。普通值按插件 ID 存 JSON；key 存系统凭据，不写回插件包。schema 表单支持常见对象/数组/枚举/基础类型；插件可用 settingsEntry 提供复杂布局，独立设置会话不影响 script 指令的运行环境。两种入口都通过同一 `sol.settings` 服务校验与保存。

- JSON Schema 使用 draft 2020-12；`default` 是注解，不自动填值。默认文档来自 settingsDefaults，安装前验证。
- `writeOnly + x-sol-secret` 标记凭据字段；普通配置、onChange、导出、同步不返回 key。嵌套凭据使用 schema 声明的稳定字段 ID，如 `service.apiKey`。
- 同步由宿主执行：普通配置与 KV 可逐项跨设备同步，凭据、`secretRefs` 与标记值永不进入同步载荷；插件没有同步 API，也不能自行上传配置。目标设备版本不兼容时保留本地配置，不运行插件自定义迁移脚本。
- `settings.set` 替换完整普通 values，要求 expectedRevision；冲突重读，失败不发布内存快照。
- endpoint 不能因编辑配置获得额外网络权；使用由声明 originSetting 指向的配置地址时，新增或更改 origin 需要明确授权。只授权受限路径，每次请求及重定向重新校验。
- 原生操作系统权限与插件授权分开。已授予 screen:record 不等于 macOS 屏幕录制或麦克风权限已满足。

插件桥从实际调用来源确定身份，不信任请求里的 pluginId 或 sessionId。`ui` 从实际 WebView、当前来源和会话映射识别；`script` 从宿主创建的 helper 进程句柄识别，进程创建时绑定插件 ID、session 与 invocation。Tauri Capability 只给予隔离 WebView `plugin_bridge` 入口；script 不加载 WebView、不获得 Tauri IPC，只通过宿主提供的 stdin/stdout 桥通信。细粒度能力由 Rust 桥逐次校验。宿主自定义命令纳入 AppManifest ACL，不能把主窗口的高权限授予其所有子 WebView。技术依据见 [Tauri 参考](./reference/tauri.md)。

## 4. 会话、完成与任务

### 4.1 运行时握手

SDK 包 SemVer、宿主版本与 API 协议是三个维度。插件自行打包 SDK / UI 依赖，不要求与宿主依赖版本字符串完全相同。清单 `apiVersion` 与 ready 的 `apiVersion` 必须是宿主支持的协议（首版为 1）；SDK ready 同时上报 sdkVersion 供诊断，同 API 的不同 SDK 版本允许工作。不支持的清单或 API 版本在安装和加载时拒绝。协议升级需保留对应旧协议适配器后才能兼容，不静默忽略不兼容协议。

插件可声明 SemVer `minHostVersion`，安装和启动加载时均校验，宿主过低时拒绝并提示升级。`host.getInfo()` 返回 apiVersion / hostVersion，新增可选能力先用 `host.getCapabilities()` 探测；缺失时禁用对应功能或提示升级。不能把版本一致视作权限授予，也不能把未支持能力伪装为成功。

**script 握手。** 确认后宿主创建独立 helper 进程，加载已校验的自包含 JS bundle，并注入 `@sol/sdk` 的脚本桥。入口先调用 `sol.commands.register(handler, callback)`，再调用 `sol.commands.ready()`；宿主校验本条指令所需的 handler 已注册后才发送 `invoke`。handler 返回即完成，失败返回 `SolError`；完成后宿主记录使用、应用 afterSuccess 并销毁进程。每次顶层调用新建进程，不常驻、不共享全局状态；测量后再判断是否需要缓存。

script 进程使用 stdin/stdout 的 JSON Lines 协议：宿主发送 init / invoke / cancel / bridge-result，运行时发送 ready / bridge / complete / error / log。stdout 只承载协议帧，日志通过 SDK `log` 或 stderr 输出。宿主从进程句柄确定插件、session 与 invocation，不接受请求体中的 pluginId。ready 与 handler 有独立超时；取消、超时、崩溃都终止进程并清理订阅。并发进程数、内存与输出速率由宿主限额控制。

script 不加载 HTML/CSS/DOM，不提供 Node、`fetch`、WebSocket、文件系统或原生模块；`setTimeout`、`AbortController` 等最小运行时能力由脚本环境提供，外部 I/O 必须通过 SDK。业务需要界面时，应使用 `ui` 指令，而不是在 script 中伪造页面。

```ts
import { sol } from "@sol/sdk";

sol.commands.register("copyInput", async (ctx) => {
  const text = ctx.input?.kind === "text" ? ctx.input.text : ctx.query;
  await sol.clipboard.writeText(text, { invocationId: ctx.invocationId, signal: ctx.signal });
});
await sol.commands.ready();
```

**ui 握手。** 页面先注册生命周期监听（onEnter / onLeave / onDispose 等），再调用 `sol.commands.ready()`。宿主校验后发送首次 `onEnter`；同一页面被新输入复用时取消旧 invocation 并发送新 `onEnter`。握手失败保留启动器并反馈，不无限等待。页面按 `entry` 加载，`presentation` 决定宿主创建 embedded 页面、detached 窗口还是 overlay 覆盖层。

### 4.2 页面复用、分离与覆盖层

宿主确认框绑定发起会话所属窗口；script 没有页面时绑定启动器窗口。显示期间抑制失焦隐藏，关闭后恢复窗口焦点和失焦策略。SDK 的 ui.confirm 等待用户选择，不使用普通桥请求的自动超时。

宿主负责 Header、边框、圆角、内容可用矩形和 Esc 返回搜索；插件负责内容区内的 padding / gap。插件可以直接复用 `@sol/ui`，页面以 `ScrollArea` 提供滚动，不显示浏览器原生滚动条。宿主不额外添加内容留白。

**主题预注入。** 宿主在创建 ui WebView 时把原生背景色设为当前 `--background` 的实色值，并在插件入口执行前向 document 根元素写入完整主题令牌和 `.dark` 状态；插件样式与入口脚本在其后加载，首帧和未绘制区域不能露出 WebView 默认底色。`--background`、`--card`、`--foreground`、`--border` 等令牌只由宿主写入，插件页面通过 `var()` 消费；不得在 `html`、`body`、根挂载点或铺满视口的容器上设置与宿主不一致的页面底色，也不得用 `!important` 覆盖注入变量。主题切换时宿主同时更新原生背景色与根元素状态，不重载页面、不丢失页面状态；`overlay` 的底色由宿主按捕获场景决定（允许透明），插件不得自行设置窗口底色。

分离窗口在启动器所在显示器的工作区居中，按物理坐标处理 DPI。独立 Header 仅显示插件名，不显示指令名。更多菜单在 Windows / macOS / Linux 统一使用 Tauri 原生菜单，外观跟随系统，无独立菜单 WebView，无菜单区域动态裁剪。原生菜单关闭前在后台任务等待，菜单期间抑制失焦隐藏，关闭后恢复失焦策略；Esc / 外部点击由系统处理。菜单事件监听只注册一次，动作携带会话与所属窗口，执行时校验当前归属，过期事件不作用于迁移后的插件。重新加载、分离、隐藏与关闭均由宿主处理；普通 ui 指令分离后不提供收回，关闭即销毁独立会话，只有宿主设置支持收回主窗口。

`sessionId` 表示页面或一次 script 调用，`invocationId` 表示一次明确调用。`embedded` 默认按 commandId 复用，已分离时再次调用显示并激活原窗口；无输入保留内容，有新输入取消旧 invocation 并发送新 onEnter。旧响应、旧 complete 和旧能力请求不能覆盖新调用；插件在异步渲染前也检查 signal。

`embedded` 分离迁移同一内容 WebView 和 session，不重复执行业务。必须先真实验证 Tauri 子 WebView 的嵌入/reparent/焦点/叠层；失败保留原面板。不用复制第二个页面冒充状态保留。`detached` 指令直接创建独立窗口；需要同时保留多个内容窗口的指令显式声明 `multiple`。

`overlay` 是宿主创建的覆盖层/悬浮窗口，用于插件自定义截图选区、标注工具栏或录屏控制条。宿主决定窗口边界、显示器与 DPI、置顶、焦点、Esc、超时和销毁；插件只在给定 WebView 内渲染内容，不能改变窗口层级、创建任意透明窗口或后台常驻。overlay 仅允许声明 `screen:capture` 或 `screen:record` 的 ui 指令使用，单实例。屏幕像素、目标选择、捕获和录制任务仍由宿主 `screen.*` 提供；UI 关闭或崩溃时，宿主保留录制任务和托盘恢复入口。

ui 页面的 ready/onEnter 接收成功后记录一次使用；后续复制、分离不重复计数。`commands.complete(invocationId, result?)` 表示业务成功结束，只有当前 `embedded` 页面按 returnToSearchAfterExecute 返回搜索；`detached` 与 `overlay` 不因该设置自动关闭。不能在结果刚显示时自动退出。

隐藏保留页面和任务，但会话不可见且空闲达到 `pluginSessionIdleMinutes`（默认 10 分钟，0 表示不回收）时由宿主销毁；×/返回搜索立即销毁普通面板。独立 Header、固定按钮、更多菜单、拖拽和绿/黄/红窗口按钮由宿主统一实现；插件只配置子输入，不绘制重复 Header。`overlay` 不显示普通 Header，关闭/取消由宿主提供的覆盖层控制或 Esc 处理。

**会话空闲回收。** 计时仅在会话不可见且无进行中 invocation、阻塞确认框或原生任务时运行；恢复显示、再次调用与分离迁移重置计时，隐藏页面的普通 bridge 请求不重置，插件不能通过轮询保活。超时后宿主先发送 dispose 并给予短暂宽限，再关闭 WebView 与 session；未完成的跨插件调用按取消结束，迟到响应与旧 session 请求返回 INVALID_CONTEXT。回收会丢失页面状态、草稿与异步结果，再次打开创建新会话并重新握手。活动原生任务不随会话销毁，任务结束后若会话仍不可见再重新计时。overlay、独立设置窗口与 script 进程不受该设置影响；该字段只由宿主设置控制，插件清单不能声明或覆盖。设置即时生效：调低后已超期会话在下一轮回收，调高不恢复已销毁会话。

**每插件行为。** 宿主为每个插件保存 `terminateOnBackground`（退出即结束）、`autoDetach`（自动分离窗口）、`launchAtStartup`（跟随启动）与 `sessionIdleMinutes`，属于宿主偏好而不是插件配置；SDK 不暴露，插件清单不能声明或覆盖。三个开关默认关闭，`sessionIdleMinutes` 默认跟随全局。退出即结束在宿主进入后台时立即销毁该插件所有不可见 ui 会话（可见 detached 窗口与 overlay 保留），优先于空闲时长；自动分离仅对 embedded 且 detachable 的 ui 指令生效，打开时复用已有会话或新建会话，并直接以分离窗口显示；跟随启动只对 ui 指令生效，宿主启动时最多预创建一个隐藏会话（优先最近使用的启用 ui 指令，否则第一条启用且 embedded、single 的 ui 指令），不显示、不发送 onEnter、不记录使用，首次显示前不参与空闲回收与退出即结束。预创建不等于允许后台执行：首次 onEnter 前除生命周期注册、commands.ready、host.getInfo 与 settings.get 外，业务与副作用 API 返回 INVALID_CONTEXT。script 指令不显示这些设置，仍按调用创建和销毁。Header 更多菜单与已安装插件卡片编辑同一份偏好，修改即时生效。

### 4.3 跨插件调用

`commands.open` 进入 ui 指令；`commands.call` 调用 script 指令或声明 argsSchema/resultSchema 的 ui 指令并等待结果。调用方通过公开参数/结果交换数据，不读取目标插件的私有配置或凭据。ui 通过 `commands.complete(invocationId, result)` 提交 `ActionResult`，宿主校验其中 data 满足 resultSchema 后兑现调用方 Promise；校验失败拒绝本次提交，调用仍可纠正后完成。ui 业务失败通过 `commands.fail(invocationId, error)` 使调用方 Promise reject 为脱敏 SolError，不执行成功后的返回搜索策略；非程序调用时由宿主展示错误并保留页面。两个终结方法只允许所属 session 的当前 invocation；相同终结提交重试幂等，终结后不同结果或旧调用均返回 INVALID_CONTEXT。页面销毁、调用被替换或调用方取消/超时时，未完成的 call 以相应错误结束，不无限等待。

程序调用不应用目标 script 的 afterSuccess、不隐藏调用页面、不计用户启动统计。只能调用清单 scopes.commands 声明且获准的目标；检查目标启用、输入/结果 schema、资产转授和取消。递归调用链禁止循环并限制深度；script 与 ui 可互相调用，但目标插件仍按自身类型运行。涉及在线数据发送时遵循已授权的服务与范围，服务地址变化重新授权。

### 4.4 原生任务

原生任务由 Rust 和插件 ID 持有，独立于 UI 页面、script 进程与 invocation。隐藏或重建页面、script 进程退出都不重复启动或结束任务；新页面读取任务快照后恢复订阅。插件禁用、更新、卸载或应用退出前先处理活动任务和待保存结果；保存失败保留结果并反馈，不能先切换插件或清除数据。录制槽位、格式与控制规则见本文 SDK 契约。

## 5. 开发与分发

官方 `plugins/developer-tools` 提供创建、导入、开发注册、校验、打包与调试入口。用户选择目标空目录和 script/ui/混合模板，填写元数据后直接生成工程文件；模板内含清单、图标、配置 schema/defaults、模块化源码、构建配置和一条可运行指令。模板跟随开发工具插件维护，生成前校验目录，发生重名拒绝覆盖，失败仅清理本次创建的文件。

开发工具经宿主目录选择器获得限于目标根的 pathToken；宿主对每个相对路径验证真实路径和符号链接，校验并打包已构建的目录。开发注册、打包、重载属于 `developer:manage` 专项能力，仅授予随应用分发并由宿主校验身份的官方开发工具；不以插件名或自行声明的 ID 信任第三方。普通文件能力不能注册开发来源或改变安全策略。

生成模板文件属于开发工具产品能力，可使用插件内模板直接写入；Sol 工作区骨架仍按开发规范由生成器建立。生成后展示终端安装、构建命令，由作者显式执行，不静默安装依赖或运行 shell。开发工具自身随应用分发，解除“先有插件才能创建插件”的引导依赖。

参考 [uTools 创建插件](https://www.u-tools.cn/docs/getting-started/create-plugin.html) 的开发工具入口与工程生成流程；Sol 的权限、运行时和清单以本文为准。

```text
plugins/script-example/
├─ sol.plugin.json
├─ assets/icon.png
├─ src/commands/__tests__/
└─ dist/index.js              单文件、无外部 import 的 script 入口

plugins/ui-example/
├─ sol.plugin.json
├─ assets/icon.png
├─ src/views/__tests__/
├─ dist/view.html
└─ dist/capture.html          overlay 或普通页面入口
```

script 入口必须自包含：SDK 与业务代码打进同一文件，不能依赖 Node 内置模块、原生模块或运行期网络加载。ui 页面可用 Vite 多入口；overlay 页面与普通页面一样是插件包内 HTML，但只由宿主覆盖层窗口加载。清单入口必须与构建后的实际路径一致。

开发来源必须显式登记插件 ID、入口和本机 origin；script 开发同样只加载已登记 bundle，生产只加载已安装包，不探测开发服务器。ui 的 CSP、桥身份与能力校验在开发环境同样有效；script 进程身份、入口路径和桥能力在开发环境同样校验，热更新不能跳过授权。

市场索引提供插件 ID、版本、包地址与摘要，包放 releases/<id>/<version>.zip。来源可以是索引文件、本地/远程目录（读取目录内 `index.json`）或 Git 仓库（浅克隆到 `~/.sol/cache/git-market` 后读取 `index.json`），一个来源可包含多个插件。宿主可同时配置多个来源，按插件 ID 聚合最高版本并保留全部提供来源；单个来源失败不影响其他来源。相对包地址按索引所在目录或索引 URL 解析。安装经过暂存、压缩路径/清单/schema/入口/摘要校验、授权、原子激活和注册，并把来源 ID 写入安装记录；已从某一来源安装的插件不从另一来源静默替换。用户配置与数据位于包目录之外。摘要保障内容完整性，不能独立证明发布者身份。

更新先验证新增权限/endpoint 和配置兼容，处理活动任务，再关闭旧会话与切换活动包；失败保留旧包与用户数据。卸载提供“移除代码”和“清除用户数据”区别，文件快照、凭据和固定历史不得无提示清除。具体持久化见 [05](./05-数据与同步.md)。

<a id="sdk-api"></a>

## 6. SDK API 契约

本节定义 `@sol/sdk` 的公共 API。能力按路线图接入，未支持能力返回 `UNSUPPORTED_PLATFORM`，不得以空结果表示成功。公共类型统一维护在本文 [SDK 类型定义](#sdk-types)，可提取为声明文件进行 TypeScript 严格检查。SDK 以 ESM 发布，导出 `sol` 及所有公共类型，不依赖 Vue、React、DOM 组件或插件作者的构建框架。

同一套 API 在两种运行环境提供：`ui` 页面运行在宿主管理的 WebView；`script` 运行在宿主创建的独立 QuickJS 进程。UI 专属方法（子输入、窗口控制、资产 URL、页面生命周期）在 script 下返回 `INVALID_CONTEXT`；script 的进程创建、完成和销毁由宿主管理，不作为公共 API。script 进程生命周期与一次 invocation 相同，不能依赖订阅跨调用常驻。

### 6.1 模块与公共入口

SDK 分 `api`、`core`、`utils` 三层：`api` 每项能力一个文件，`core` 放桥与调用基础设施，`utils` 放无状态工具；`src/index.ts` 仅组装 `sol` 并重导出公共类型，不承载桥或业务实现。插件统一使用 `import { sol } from "@sol/sdk"`，不导入内部模块。

```text
packages/sdk/src/
├─ index.ts                   sol 聚合与公共类型导出
├─ api/                       每项能力一个文件，导出对象与公共类型
│  ├─ host.ts                 信息、能力与主题
│  ├─ commands.ts             注册、握手、调用与完成
│  ├─ lifecycle.ts            进入、离开、可见性、分离与销毁
│  ├─ ui.ts                   子输入、确认与反馈
│  ├─ window.ts               当前窗口与分离
│  ├─ settings.ts             配置与凭据
│  ├─ storage.ts              插件 KV
│  ├─ icons.ts                实体图标
│  ├─ assets.ts               受控二进制与图像编辑
│  ├─ clipboard.ts            当前剪贴板、历史与回贴
│  ├─ files.ts                选择、读取、写入与路径定位
│  ├─ notification.ts         系统通知
│  ├─ network.ts              网卡与 IP
│  ├─ http.ts                 受控网络请求
│  ├─ browser.ts              外链
│  ├─ process.ts              进程与端口
│  ├─ system.ts               固定系统动作
│  ├─ screen.ts               捕获、长图与录制
│  ├─ ocr.ts                  本地识别
│  ├─ developer.ts            官方开发工具专用能力
│  └─ log.ts                  结构化日志
├─ core/                      桥、传输、错误与调用封装
│  ├─ bridge.ts               请求、取消、订阅与 webview/script 传输
│  ├─ transport.ts            运行环境探测
│  ├─ errors.ts               错误码与 SolError 重建
│  └─ call.ts                 通用调用、事件与 ui 上下文检查
└─ utils/                     无状态工具
   └─ base64.ts               二进制过桥编码
```

每个 api 文件同时维护实现与公共类型，不为单项能力建目录；screen 这类复合能力在同一文件内用子命名空间组织 capture、scroll、record。跨模块 DTO 由 `@sol/core` 唯一定义，SDK 重导出供作者使用。api 只依赖 core 与契约，不通过根入口互相循环导入。测试放在 `src/__tests__` 并按能力分文件。script/ui 选择对应传输，公共入口不访问 DOM 或初始化 Tauri，UI 专属方法在调用时检查上下文。

能力组织参考 [uTools API](https://www.u-tools.cn/docs/api-reference/events.html) 的生命周期、窗口、输入、复制、存储和系统能力分组；Sol 使用受控服务桥提供对应能力，不向插件暴露 Node 或任意原生模块。

### 6.2 调用与传输

```ts
import { sol } from "@sol/sdk";
import type { InvocationContext } from "@sol/sdk";
```

除监听注册与 log 外，能力调用返回 Promise。失败 reject 为 `SolError`，不返回含糊的布尔成功状态；业务预期的部分失败用专用返回类型表达，例如 TerminateResult 和 PasteResult。

`ui` 通过 Tauri `plugin_bridge` 调用；`script` 通过宿主注入的脚本桥写入 stdin/stdout JSON Lines 帧，由宿主代理同一组方法。两种传输都使用 `{requestId, invocationId, method, params}` 与 `{requestId, ok, result|error}` 结构，所有 params/results 在边界校验。script 的插件 ID、session 与 invocation 由宿主从进程句柄绑定，请求中的标识只用于路由，不构成凭据。

`CallOptions` 接收 invocationId、本地 `AbortSignal` 和 timeoutMs。SDK 为请求分配 requestId，信号通过取消消息通知宿主，不序列化 AbortSignal；宿主针对可取消 I/O 与查询停止工作。取消不会撤销已提交的系统操作。常规请求由宿主设定有限超时，记录停止、视频封装等操作有各自超时预算；插件的 timeoutMs 不能绕过宿主上限。script 环境提供最小 `AbortController`/`setTimeout` 兼容层，长同步计算由宿主超时终止进程。

新的业务调用必须传入捕获的 ctx.invocationId，包括 files、developer、notification.show、commands.open/call、HTTP、IP、剪贴板写入/回贴、进程结束、system.run、screen.select/createSelection/capture/scroll.start/record.start、OCR；宿主拒绝已替换的调用。signal 用于取消但不能代替身份关联，旧异步回调不能从全局当前上下文借用新 ID。配置/主题/UI/窗口/资产读取等是会话自有操作；已存在录制或长图任务的 get/control/subscribe 按 pluginId 与当前 session 授权，不绑定创建任务时的旧 invocation，因此控制器可重建。设置会话的授权 HTTP 测试可没有 invocationId，其余业务入口缺失返回 INVALID_CONTEXT。

宿主以 `{requestId, ok, result}` 或 `{requestId, ok:false, error:{code,message,details}}` 响应。SDK 将脱敏错误重建为 Error 对象，不只依赖编译期类型。

大图像、文件和视频用资产 ID 与受控二进制协议。`Uint8Array` 方法采用二进制上传/响应，不能把字节数组逐元素转为 JSON；ui 浏览器展示用 `assets.getUrl`，返回链接只在所属会话授权下有效，script 不能使用该 URL 方法。录屏原始帧不通过 JS IPC。

每个订阅返回 `Unsubscribe`，重复调用取消订阅安全。ui 会话销毁或 script 进程结束时，宿主清理订阅、资产持有和未完成请求；插件仍应主动清理。不能依赖崩溃时 onDispose 必达，script 进程结束不保证收到 onDispose。

### 6.3 输入、资源与坐标

| 类型                   | 规则                                                                                               |
| ---------------------- | -------------------------------------------------------------------------------------------------- |
| InvocationContext      | 原始 query + 可选完整 input + args，含命令/会话/调用 ID、variantId、触发来源和本地 signal          |
| InputPayload           | text、image、paths 联合；文件/目录保留逐项类型，可混合                                             |
| PathItem               | pathToken 为受控文件句柄；displayPath 仅展示，不能据此请求任意磁盘路径                             |
| ClipboardContent       | primary 与同次复制 alternatives；HTML/RTF 与语义原格式保留                                         |
| ImageInput / AssetInfo | 用 assetId 访问获准内容；图像 width/height 为资产像素尺寸                                          |
| ProcessRef             | pid + startedAt，startedAt 是平台进程出生标识的稳定序列化值，不能只凭 PID                          |
| CaptureSelection       | targetId 是宿主发行的选择句柄，绑定 sourceId/rect/会话；传入伪造、过期或跨会话对象拒绝             |
| Rect / Point           | 捕获来源 bounds/selection.rect 为桌面物理像素，可负坐标；图片编辑/OCR/取色坐标为资产左上角起的像素 |
| Annotation             | 屏幕录制标注相对选区左上角，原生转换到录制帧；图片标注相对资产像素                                 |
| Color                  | RGB 为 0–255，a 为 0–1；hex 为明确的颜色编码，取色读取图像像素                                     |

宿主返回 CaptureSource.scaleFactor，UI 将 CSS 选区转换成物理像素后交宿主校验。跨屏 DPI 不允许假定统一缩放；源窗口移动/关闭时选择句柄失效，重新选择。裁剪后再标注：ImageEdit 内所有标注和打码坐标相对裁剪后的图像，越界拒绝。

### 6.4 宿主信息、生命周期与命令

| API                            | 参数与返回                                                     | 上下文与错误                                                                               |
| ------------------------------ | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| host.getInfo                   | HostInfo：平台、locale、主题和当前 presentation                | 所有会话；presentation 为 embedded/detached/overlay/script/settings；不返回机器标识        |
| host.getCapabilities           | feature 名数组 → 每项 supported/authorized/osPermission/reason | 不主动弹系统授权；支持与授权分别判断                                                       |
| host.requestOsPermission       | feature → 授权状态                                             | 只能申请已获插件授权的系统功能；用户操作触发，不反复自动弹窗                               |
| host.onThemeChange             | 回调 ThemeSnapshot                                             | ui 会话；script 在调用开始时读取 getInfo，不提供跨调用主题订阅                             |
| commands.register              | handler 名、ActionHandler → Unsubscribe                        | script；只允许清单声明的 handler，同名重复注册报错                                         |
| commands.ready                 | 无参数 → void                                                  | script 注册后、ui 生命周期注册后显式握手；重复 ready 幂等，缺 handler 返回 INVALID_CONTEXT |
| commands.open                  | commandId、CommandCall → invocation/session/reused             | 两种指令均可；目标必须为 ui 指令，验证 commands:call 及目标 scope                          |
| commands.call                  | commandId、CommandCall → ActionResult                          | 两种指令均可；目标需声明 argsSchema/resultSchema；等待结果，程序调用不应用目标隐藏策略     |
| commands.complete              | invocationId、可选 ActionResult → void                         | 仅 ui 页面；script 以 handler 返回表示完成；幂等，不重复 usage；旧调用返回 INVALID_CONTEXT |
| commands.fail                  | invocationId、SolError → void                                  | 仅 ui 页面；报告业务失败并终结调用，不应用成功策略；身份与幂等规则同 complete              |
| lifecycle.onEnter              | 回调 InvocationContext                                         | 仅 ui；首次/复用页面接收输入；新 invocation 取消旧 signal                                  |
| lifecycle.onVisibilityChange   | boolean                                                        | 仅 ui；显示/隐藏；不意味着录制任务结束                                                     |
| lifecycle.onPresentationChange | Presentation                                                   | 仅 ui；分离成功通知；失败不改变 presentation                                               |
| lifecycle.onLeave              | replaced/returned/closed/disabled                              | 仅 ui；清理当前 invocation 工作                                                            |
| lifecycle.onDispose            | 无参数                                                         | 仅 ui；清理整个 session；崩溃不能保证送达                                                  |

feature 是本章权限表中的能力名称；screen:capture 与 screen:record 另提供 `screen:scroll-auto`、`screen:scroll-manual`、`record:mp4`、`record:gif`、`record:system-audio`、`record:microphone`、`record:pause` 子能力状态。子能力仍需要父能力授权。

script handler 收到 InvocationContext，成功返回 void 或 `{data: JsonValue}`。公开可调用指令的 data 必须满足 resultSchema；失败可抛 SolError，普通错误由宿主脱敏为可展示错误，不把堆栈路径、key 或请求头暴露到调用方。handler 返回后进程结束，未 await 的异步工作不保证完成。

### 6.5 UI 与窗口

| API                    | 参数与返回                            | 约束                                                                                       |
| ---------------------- | ------------------------------------- | ------------------------------------------------------------------------------------------ |
| ui.setSubInput         | SubInputOptions 或 null → void        | 仅 ui 的 embedded/detached/settings；overlay 与 script 无普通 Header，返回 INVALID_CONTEXT |
| ui.onSubInput          | change/submit 与完整 value            | 仅 ui；change 只在 IME 组合完成后通知，Enter 选词不触发 submit                             |
| ui.toast               | message、tone → void                  | script 与 ui 均可用；由宿主在调用所在场景反馈，文本不渲染为 HTML                           |
| ui.confirm             | title/message/button labels → boolean | script 与 ui 均可用；宿主确认弹层，不可用来绕过插件权限授权                                |
| window.hide/show/close | 无参数 → void                         | 仅 ui；overlay 只能请求关闭自身；活动录制关闭走保护流程                                    |
| window.detach          | 无参数 → void                         | 仅 ui 的可分离 embedded；迁移保留 session，失败仍保留原面板                                |
| window.setAlwaysOnTop  | boolean → void                        | 仅 ui 的 detached；embedded/overlay 不修改整个宿主置顶策略                                 |
| window.pinImage        | 获准 assetId → 新 sessionId           | 仅 ui；本插件独立图片置顶窗口，多实例，持有资产；需要 screen:capture                       |

宿主负责 embedded 的胶囊/搜索/更多、detached 的图标/名称/搜索/更多/窗口控制，以及 overlay 的窗口边界、焦点、Esc、超时和销毁。SDK 不提供随意创建透明窗口或给任意窗口注入 HTML 的接口。截图/录屏插件可在 overlay 内自定义选区与工具栏，但必须通过 `screen.*` 获取像素和创建任务；不能自行覆盖其他应用或后台常驻。预览视频/GIF 使用 assets.getUrl 配合 HTML video/img，仅 ui 可用。

### 6.6 配置、凭据与 KV

| API                   | 参数与返回                             | 约束                                                        |
| --------------------- | -------------------------------------- | ----------------------------------------------------------- |
| settings.get          | 可选泛型 → `{revision,values}`         | 自己插件的普通配置；不含 secret 值和引用                    |
| settings.set          | 完整 values、expectedRevision → 新快照 | schema 校验且原子保存成功后发布，revision 冲突返回 CONFLICT |
| settings.reset        | expectedRevision → 默认普通快照        | 重置普通字段；不删除 key，不重置其他插件                    |
| settings.onChange     | 完整普通配置快照回调                   | 含 revision，不含敏感字段；动态指令投影在保存成功后刷新     |
| settings.hasSecret    | 声明 field → boolean                   | 可显示是否配置，不返回凭据内容                              |
| settings.setSecret    | 声明 field/value → void                | 凭据存储失败不保存虚假引用，输入 UI 不回显旧 key            |
| settings.getSecret    | 声明 field → string 或 null            | 需要 secrets:read，推荐 HTTP auth 由宿主注入来减少明文接触  |
| settings.removeSecret | 声明 field → void                      | 幂等，独立于普通配置 reset                                  |
| storage.get           | key → JSON 或 null                     | 所属 plugin_id 下的 KV，不允许任意 SQL                      |
| storage.set/remove    | key/value → void                       | JSON 校验、大小限额与事务；不存 key、大文件或剪贴板历史     |
| storage.keys          | 可选 prefix → string[]                 | 只列本插件；有宿主数量上限                                  |

插件配置入口位于已安装插件页面，Header 更多菜单另提供插件行为快捷开关，两者编辑同一份宿主偏好。默认使用宿主渲染的 schema 表单；插件可用 settingsEntry 打开独立设置 session，不执行命令或计 usage。字段 field 是 schema 明确声明的稳定 ID，可含多引擎命名空间；不允许临时新增未声明的 key 名绕过权限。同步载荷按插件整体传输配置、按键传输 KV；单键 64KB、单插件 KV 总量 1MB，凭据不参与同步，插件应使用 secret API 而非 KV 保存密钥。

### 6.7 图标与资产

| API                   | 参数与返回                                | 约束                                                                                                   |
| --------------------- | ----------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| icons.resolve         | IconRequest → IconAsset                   | 应用/默认浏览器/进程/路径/系统对象获取 OS 实际图标；插件使用真实包内资产；不可访问任意其他插件内部资源 |
| assets.info           | assetId → AssetInfo                       | 获准资产；文件信息不自动授予读取                                                                       |
| assets.read           | assetId → Uint8Array                      | 二进制读取，大小受宿主限额；大媒体优先 getUrl                                                          |
| assets.getUrl         | assetId → `{url,release}`                 | 仅 ui；受控媒体 URL，会话绑定，release 回收 URL；与资产持有分开                                        |
| assets.createImage    | bytes/MIME → ImageInput                   | 仅有效 PNG/JPEG/WebP，实际解码检查尺寸/大小，不信任 MIME 字符串                                        |
| assets.editImage      | assetId/ImageEdit → 新 ImageInput         | 裁剪/标注/打码合成新资产，原资产不变                                                                   |
| assets.retain/release | assetId → void                            | 平衡会话持有次数；release 不直接删除其他使用者持有的文件                                               |
| assets.export         | assetId/ExportOptions → saved/displayPath | assets:export，宿主保存对话框；用户取消 saved=false，取消不是写入失败                                  |

实体显示规则：搜索结果、胶囊、剪贴板与 Header 使用同一个图标服务；文件/目录为系统实际图标，应用为实际应用图标，图片为真实缩略图，插件为自带资产。请求尚未完成显示占位空间，失败可显示首字母/名称；不以通用 Icon 组件伪装系统图标。

export format 与资产类型必须兼容。图片转码可由资产服务完成；录制 MP4/GIF 格式在 record.start 选择，export 不承担视频跨格式转码。置顶、预览、历史项和正在运行的任务持有资产，清理不能删除这些内容。

### 6.8 剪贴板与历史

| API                        | 参数与返回                   | 权限与语义                                                                |
| -------------------------- | ---------------------------- | ------------------------------------------------------------------------- |
| clipboard.read             | → ClipboardContent 或 null   | clipboard:read；读取当前内容，不隐式创建历史项                            |
| clipboard.write            | 完整 ClipboardContent → void | clipboard:write；所有平台可支持格式经适配器恢复，不支持格式明确反馈       |
| clipboard.writeText        | text → void                  | 纯文本写入；不会自动回贴                                                  |
| clipboard.writeImage       | assetId → void               | 解码合法图像并恢复平台图片格式                                            |
| clipboard.writePaths       | PathItem[] → void            | 保留文件/目录对象及混合项；快照文件映射到快照路径，不写成文本             |
| clipboard.onChange         | 无内容通知                   | clipboard:read；收到后显式 read，宿主抑制自写循环                         |
| clipboard.paste            | 历史 itemId → PasteResult    | clipboard:paste + clipboard:history；恢复原格式、隐藏、恢复目标、系统粘贴 |
| clipboard.history.list     | HistoryQuery → HistoryPage   | clipboard:history；limit 受限，opaque cursor，文本/类型/固定筛选          |
| clipboard.history.get      | itemId → item 或 null        | 获准历史；null 表示已经删除，不返回失效资产权限                           |
| clipboard.history.remove   | itemIds → void               | 事务删除，资产在无人持有后清理；固定项显式删除可删除                      |
| clipboard.history.pin      | itemId/pinned → void         | 更新固定状态，固定项不被常规保留期清理                                    |
| clipboard.history.onChange | 无内容通知                   | 新采集、快照完成、删除、固定或过期触发，页面重读分页                      |

文件内容在历史采集时复制到宿主快照资产，目录保存路径引用。snapshotState 和每项 availability 区分保存中/失败/部分成功；snapshotError 与每项 error 返回脱敏失败原因；保存中不能回贴未完成副本，用户可以查看失败原因；整条存在未完成/失效项时 paste 拒绝回贴并返回 pasted=false、clipboardRestored=false，不隐式丢弃部分文件。不能静默把失败快照冒充 ready。文件快照持久化后原文件删除仍能回贴；目录不存在时 PasteResult.reason 明确提示 TARGET_UNAVAILABLE，并且不部分回贴；调用标识/权限无效仍 reject SolError。

剪贴板写入已完成但系统粘贴因焦点/权限失败时，PasteResult 为 pasted=false、clipboardRestored=true；UI 提示手动粘贴。该结果不表示目标应用一定接受了格式，真实系统验收检查目标实际内容。唤起前前台目标由宿主捕获，不由插件伪造窗口句柄。

剪贴板历史同步是宿主能力，默认关闭；插件不能主动触发上传或指定远端范围。同步来的文本与图片条目与本地条目使用同一历史 API，但文件/目录项、快照与录屏不进入普通同步；远端图片按需下载，未下载时只读元数据且正文不可用。删除以 tombstone 传播，插件观察到删除后不能重新上传。

### 6.9 网络、浏览器与进程

| API                | 参数与返回                                   | 权限与约束                                                                                                  |
| ------------------ | -------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| network.interfaces | → NetworkInterface[]                         | network:interfaces；名称、状态、地址族与作用域                                                              |
| network.getLocalIp | LocalIpOptions → string                      | 同权限；优先选指定有效网卡，否则非回环有效 IPv4/IPv6，空结果 NOT_FOUND                                      |
| browser.open       | URL → void                                   | browser:open；仅 http/https，交默认浏览器；禁止 JS/file/custom scheme                                       |
| http.request       | HttpRequest → HttpResponse                   | http 与 origin/path scope；每次重定向复查，限制响应大小和超时                                               |
| process.list       | ProcessQuery → ProcessEntry[]                | process:list；名称模糊、数字端口过滤；端口不可读取时 portsAvailable=false，不伪装空端口                     |
| process.terminate  | ProcessRef、graceful/force → TerminateResult | process:terminate；结束前复核出生标识，结束后验证退出；系统拒绝提供手动命令                                 |
| system.run         | lock/sleep/empty-recycle-bin → void          | system:lock / system:sleep / system:empty-recycle-bin；仅声明的固定动作，回收站清空由宿主确认，无任意 shell |

HTTP 非 2xx 返回 HttpResponse.status，由引擎适配器映射 PROVIDER_ERROR/QUOTA_EXCEEDED；网络断开、超时、JSON 解码错误分别明确，不吞错误当空结果。请求默认不自动重试有副作用方法。auth 从本插件声明凭据注入 header/query/form，凭据只发获准 origin；重定向跨 origin 禁止转发认证。插件自己的普通 headers/body 不得包含从 SDK 获得的明文 key 写进日志。

插件未获 process:terminate 授权直接返回 PERMISSION_DENIED，不泄露目标信息；已获授权但操作系统拒绝结束，返回 TerminateResult 的失败原因与手动命令。结束进程的出生标识不一致返回 TARGET_CHANGED，不继续杀新进程。无法结束返回 terminated=false 与原因、经数字 PID 构造的本机 shell 手动命令；普通/强制结束及系统保护进程的实际支持由平台能力决定，不自动提权。

### 6.10 截图、长图与 OCR

| API                      | 参数与返回                                       | 约束                                                                                          |
| ------------------------ | ------------------------------------------------ | --------------------------------------------------------------------------------------------- |
| screen.sources           | → CaptureSource[]                                | screen:capture 或 screen:record；列显示器/可捕获窗口                                          |
| screen.select            | region/window/display → CaptureSelection 或 null | 宿主覆盖层，隐藏捕获相关窗口；取消返回 null                                                   |
| screen.createSelection   | CaptureSelectionRequest → CaptureSelection       | 仅 ui 用户操作触发；screen:capture 或 screen:record；校验实际来源与物理矩形后签发会话绑定句柄 |
| screen.capture           | CaptureOptions → ImageInput                      | screen:capture；捕获已选择且有效目标；包括窗口/全屏/区域                                      |
| screen.pickColor         | assetId/point → Color                            | 只读取获准图像，越界 INVALID_ARGUMENT                                                         |
| screen.scroll.start      | ScrollCaptureOptions → state                     | screen:capture；auto/manual，创建原生拼接任务，超出上限停止并反馈                             |
| screen.scroll.get        | taskId → state                                   | 仅本插件任务；用于重建页面                                                                    |
| screen.scroll.finish     | taskId → ImageInput                              | 停止采集并完成拼接；重复 finish 返回同结果，不追加帧                                          |
| screen.scroll.cancel     | taskId → void                                    | 取消并释放临时帧，幂等                                                                        |
| screen.scroll.onProgress | taskId/state 回调                                | 帧数/高度/状态，不传原始帧                                                                    |
| ocr.recognize            | assetId/OcrOptions → OcrResult                   | ocr:recognize；本地引擎，返回文本、块 ID、bounds、可选 confidence                             |

截图/录屏插件可以使用 `presentation: "overlay"` 的 ui 指令自定义选区、标注工具栏和控制条。宿主创建 overlay 窗口并管理多屏、DPI、焦点、Esc、超时与销毁；插件只在内容区绘制，像素捕获、目标句柄和录制任务仍通过 `screen.*` 获取。overlay 不代表插件获得直接读屏或创建任意窗口的能力；关闭 overlay 不结束宿主录制任务，插件必须使用任务查询与恢复接口。自定义选区通过 `screen.sources` 取得来源，将选区转换为桌面物理像素后调用 `screen.createSelection({sourceId, mode, rect}, {invocationId})`；宿主校验能力/系统权限、当前来源与坐标后签发 CaptureSelection，再交 capture、scroll 或 record 使用。region 的 rect 必须完整位于来源 bounds 内，window/display 的 mode 须与来源类型一致且 rect 等于完整 bounds；来源失效返回 TARGET_UNAVAILABLE，越界或类型不符返回 INVALID_ARGUMENT，不接受任意 targetId 或修改已签发矩形。捕获时仍按既有隐藏相关窗口与目标有效性规则处理。若插件不需要自定义覆盖层，可调用 `screen.select` 使用宿主提供的选择界面，或在 embedded/detached 页面内基于截图预览实现自定义选区。

auto 由宿主尝试滚动目标并采集；manual 监听用户实际滚动后采集，使用重叠区域配准/去重。开始时绑定目标并给出可见停止/取消控制，动态内容无法配准、不可滚动、权限不足明确提示。手动模式不能宣称可无误拼接任何页面。

OCR 在宿主后台执行，对获准资产/region 校验后调用本地模型；缺语言模型返回明确原因。OCR 块保留稳定 ID 与原 bounds，便于调用方关联后续处理结果。马赛克是合成像素操作，不保证恢复不可逆的模糊操作；对必须隐藏的文字支持实色遮挡。

### 6.11 录屏

| API                          | 参数与返回                      | 约束                                                                                                          |
| ---------------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| screen.record.devices        | → AudioDevice[]                 | screen:record，系统音/麦克风分开，平台不可用时 capability 明确说明                                            |
| screen.record.start          | RecordingOptions → snapshot     | 已选择有效目标，format/fps/音源校验；一个插件只允许一个活动或待保存任务；先导出/放弃待保存结果，冲突 CONFLICT |
| screen.record.getCurrent     | → snapshot 或 null              | 所属插件活动或待保存任务；已导出且没有临时保留需求的任务不再占用当前槽位                                      |
| screen.record.get            | taskId → snapshot               | 恢复状态，结束任务可读取结果资产                                                                              |
| screen.record.setAudio       | taskId/双音源配置 → snapshot    | 录制中分别控制启用与音量；切换设备需平台支持，失败保留原配置                                                  |
| screen.record.setAnnotations | taskId/完整 Annotation[] → void | 原生帧合成；以任务相对像素坐标绘制，批量/限频更新                                                             |
| screen.record.pause/resume   | taskId → snapshot               | 平台支持校验，暂停期间不产生视频帧或音频，音画时间轴连续                                                      |
| screen.record.stop           | taskId → RecordingResult        | finalizing → 验证可解码 → completed；并发 stop 合并，不多次封装                                               |
| screen.record.cancel         | taskId → void                   | 取消任务并清理未导出临时结果，活动任务存在时 UI 必须明确是取消录制                                            |
| screen.record.onProgress     | taskId/snapshot 回调            | elapsed/byteSize/状态/错误；先 get 再订阅并校准最新状态                                                       |

MP4 双音源需要独立采集、重采样、混音和统一时间基准；关闭其中一路不关闭另一路。GIF 选项不支持音轨，start 与 setAudio 都要求两路 enabled=false，UI 同步禁用音频控件。格式、帧率和编码器能力在开始前检验，不能录完才报告无法生成所选格式。

stop 返回的是宿主临时结果资产；先预览，再 assets.export。导出取消/失败保留结果直到用户明确放弃或清理策略确认，不能随控制器 onDispose 丢弃尚未保存的视频。录制 task、结果 asset 与控制器 session 各自独立。成功导出释放当前录制槽位，未保存结果先保留；显式放弃通过 cancel 释放槽位。宿主持久记录已封装待保存结果，使应用重启后仍能从 getCurrent 恢复，未完成录制的异常中断另按恢复策略反馈。

| 生命周期操作             | 宿主处理                                                                       |
| ------------------------ | ------------------------------------------------------------------------------ |
| 隐藏/最小化/替换查询     | 录制继续，托盘保留恢复与停止入口                                               |
| 关闭活动控制页面         | 停止并保存 / 继续录制 / 取消关闭；继续录制则隐藏页面，保存失败保留控制入口     |
| 控制页面崩溃             | Rust 任务继续，托盘重建页面后恢复快照与订阅                                    |
| 禁用/更新/卸载或退出应用 | 先停止并保存或取消管理操作；失败不切换插件或清除数据，强制终止不能保证完整文件 |

### 6.12 权限矩阵与错误

| 能力                                    | 覆盖 API                                                                                                                                   |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| 会话自有                                | host 基础查询、commands 注册/ready、toast/confirm、settings 普通值、KV、自有/输入已授予资产；ui 另有生命周期、子输入、窗口与 complete/fail |
| files:read / write                      | 选择范围内读取/定位与受限写入；选择操作本身不授予全盘权限                                                                                  |
| notifications:show                      | 系统通知                                                                                                                                   |
| developer:manage                        | 官方开发工具创建、注册、校验、打包与重载                                                                                                   |
| secrets:read                            | getSecret；HTTP auth 注入只用自己声明的凭据并要求 http scope                                                                               |
| icons:read                              | icons.resolve，来源为应用/默认浏览器/系统/获准路径及插件标识；process 来源同时要求 process:list                                            |
| assets:export                           | assets.export                                                                                                                              |
| clipboard:read / write                  | 当前内容读取/监听 / 写入                                                                                                                   |
| clipboard:history / paste               | 历史查询维护 / 目标恢复与粘贴；paste 需要两者                                                                                              |
| network:interfaces                      | 网卡与本机 IP                                                                                                                              |
| browser:open                            | 默认浏览器打开 http/https                                                                                                                  |
| http                                    | origin/path 范围内的代理请求，配置来源变更重新授权                                                                                         |
| process:list / terminate                | 进程与端口快照 / 结束已验证目标                                                                                                            |
| system:lock / sleep / empty-recycle-bin | 三个固定系统动作，每项独立授权                                                                                                             |
| screen:capture / record                 | 截屏/长图/置顶 / 原生录制及其任务控制                                                                                                      |
| ocr:recognize                           | 对获准图片进行本地 OCR                                                                                                                     |
| commands:call                           | open/call，限定目标 commandId 范围并转授必要输入资产                                                                                       |

错误码含 PERMISSION_DENIED、OS_PERMISSION_DENIED、INVALID_ARGUMENT、INVALID_CONTEXT、NOT_FOUND、CONFLICT、CANCELLED、TIMEOUT、UNSUPPORTED_PLATFORM、UNSUPPORTED_FORMAT、NETWORK_ERROR、PROVIDER_ERROR、QUOTA_EXCEEDED、IO_ERROR、TARGET_CHANGED、TARGET_UNAVAILABLE。details 只含可展示的脱敏数据，禁止 key、授权头、剪贴板正文或无关用户路径。

script 进程启动失败、异常退出或协议帧非法返回脱敏错误，不把 stderr、堆栈或本机路径直接展示给调用方；超时与取消分别使用 TIMEOUT、CANCELLED。宿主不得把崩溃当成功，也不得在进程未就绪时发送 invoke。UI 专属方法在 script 下返回 INVALID_CONTEXT，而不是伪造空结果。

log.debug/info/warn/error 接收文本与可选 JsonObject，所有会话可用；宿主按插件和 session 标记来源，设置日志等级、条目大小及速率上限，超限丢弃并汇总提示。日志不参与业务完成，禁止 key、认证头、剪贴板正文和未授权路径；后端仍作敏感字段脱敏，不能仅依赖插件自觉。

### 6.13 文件、通知与插件开发

| API                     | 参数与返回                                      | 权限与约束                                                                               |
| ----------------------- | ----------------------------------------------- | ---------------------------------------------------------------------------------------- |
| files.select            | FileSelectOptions → PathItem[]                  | ui 用户操作触发原生选择器，取消返回空数组；仅授予所选项及显式目录范围                    |
| files.readText          | pathToken、relativePath → string                | files:read；读取获准根下 UTF-8 文本，受大小上限约束                                      |
| files.writeText         | pathToken、relativePath、text、overwrite → void | files:write；默认拒绝覆盖，原子写入，禁止越界及包外符号链接                              |
| files.reveal            | pathToken → void                                | files:read；在文件管理器定位获准路径，不执行 shell                                       |
| notification.show       | title、body → void                              | notifications:show；纯文本、速率限制、系统拒绝明确反馈                                   |
| developer.createProject | rootToken、template、元数据 → void              | developer:manage；官方开发工具专用，空目录、无覆盖、清理本次残留                         |
| developer.register      | rootToken、可选本机 origin → pluginId           | developer:manage；复用宿主清单校验、授权和来源登记                                       |
| developer.validate      | rootToken → ManifestDiagnostic[]                | developer:manage；检查清单、schema、入口、路径和打包限制                                 |
| developer.package       | rootToken、destinationToken → assetId           | developer:manage；只打包已构建资源，排除凭据、依赖缓存与源码临时文件；目标存在即拒绝覆盖 |
| developer.reload        | pluginId → void                                 | developer:manage；只重载显式注册的开发插件，处理活动调用和任务，不扩大授权               |

files 的令牌由宿主选择器签发并绑定插件、会话、读写模式及目录边界，不接受 displayPath 冒充授权；相对路径必须在真实根内，文件更换或符号链接变化时重新校验。目录生成不使用任意 shell；二进制内容继续经资产服务导出。createProject 的元数据必须符合清单 schema，模板仅使用开发工具内置资源。files.writeText 的覆盖由调用方显式请求且需令牌允许，开发工程生成始终禁止覆盖。

文件与开发调用均传捕获的 invocationId，宿主先校验调用有效性；读取失败、权限不足、路径变化或磁盘写入失败返回结构化错误。通知不携带私密配置，正文由插件自行脱敏并由宿主限额处理。

<a id="sdk-types"></a>

## 7. SDK 类型定义

以下按契约列出公共声明；源码分别归属 `api/<能力>.ts`，由 `@sol/sdk` 根入口汇总导出，不合并到单一实现文件。插件业务专属的参数/结果类型由插件自己的 schema 定义。

```ts
// 公共契约；源码在 api 下按能力分文件维护。
export type JsonValue = null | boolean | number | string | JsonValue[] | JsonObject;
export interface JsonObject {
  [key: string]: JsonValue;
}
export type Unsubscribe = () => void;
export interface CallOptions {
  invocationId?: string;
  signal?: AbortSignal;
  timeoutMs?: number;
}
export type SolErrorCode =
  | "PERMISSION_DENIED"
  | "OS_PERMISSION_DENIED"
  | "INVALID_ARGUMENT"
  | "INVALID_CONTEXT"
  | "NOT_FOUND"
  | "CONFLICT"
  | "CANCELLED"
  | "TIMEOUT"
  | "UNSUPPORTED_PLATFORM"
  | "UNSUPPORTED_FORMAT"
  | "NETWORK_ERROR"
  | "PROVIDER_ERROR"
  | "QUOTA_EXCEEDED"
  | "IO_ERROR"
  | "TARGET_CHANGED"
  | "TARGET_UNAVAILABLE";
export interface SolError extends Error {
  code: SolErrorCode;
  details?: JsonObject; // 仅包含可展示的脱敏数据。
}
export interface Point {
  x: number;
  y: number;
}
export interface Rect extends Point {
  width: number;
  height: number;
}
export interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
  hex: string;
}
```

### 输入与调用契约

```ts
export interface ImageInput {
  kind: "image";
  assetId: string;
  mimeType: string;
  width: number;
  height: number;
}
export interface PathItem {
  kind: "file" | "folder";
  pathToken: string; // 宿主句柄；不等于任意文件系统读权限。
  name: string;
  displayPath: string;
  snapshotAssetId?: string; // 历史文件副本；目录没有此字段。
  availability: "available" | "missing" | "saving" | "failed";
  error?: { code: SolErrorCode; message: string };
}
export type InputPayload =
  | { kind: "text"; text: string; html?: string; rtf?: string }
  | ImageInput
  | { kind: "paths"; items: PathItem[] };
export interface InvocationContext {
  invocationId: string;
  sessionId: string;
  commandId: string;
  commandCode: string;
  variantId?: string;
  query: string; // 未裁剪的原始查询。
  input?: InputPayload;
  args?: JsonValue; // 仅用于声明了参数 schema 的命令调用。
  trigger: "launcher" | "shortcut" | "plugin";
  signal: AbortSignal; // SDK 本地对象，不跨 IPC 序列化。
}
export interface ActionResult {
  data?: JsonValue;
}
export type ActionHandler = (
  context: InvocationContext,
) => Promise<ActionResult | void> | ActionResult | void;
```

### 宿主、命令与 UI 类型

```ts
export type Presentation = "embedded" | "detached" | "overlay" | "script" | "settings";
export type CommandType = "script" | "ui";
export interface ThemeSnapshot {
  appearance: "light" | "dark";
  reducedMotion: boolean;
  fontScale: number;
}
export interface HostInfo {
  platform: "windows" | "macos" | "linux";
  locale: string;
  theme: ThemeSnapshot;
  presentation: Presentation;
}
export interface CapabilityStatus {
  feature: string;
  supported: boolean;
  authorized: boolean;
  osPermission: "granted" | "denied" | "prompt" | "not-required";
  reason?: string;
}
export interface CommandCall {
  query?: string;
  input?: InputPayload;
  args?: JsonValue;
}
export interface CommandOpenResult {
  invocationId: string;
  sessionId: string;
  reused: boolean;
}
export interface SettingsSnapshot<T> {
  revision: number;
  values: T;
}
export interface SettingsWriteOptions extends CallOptions {
  expectedRevision: number;
}
export interface SubInputOptions {
  value: string;
  placeholder: string;
  disabled?: boolean;
}
export interface SubInputEvent {
  value: string;
  event: "change" | "submit";
}
export interface ToastOptions {
  message: string;
  tone?: "info" | "success" | "error";
}
export interface ConfirmOptions {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
}
```

### 图标与资产类型

```ts
export interface IconRequest {
  source:
    | { kind: "application"; appId: string }
    | { kind: "default-browser" }
    | { kind: "path"; pathToken: string }
    | { kind: "process"; process: ProcessRef }
    | { kind: "plugin"; pluginId: string }
    | { kind: "system"; object: "text" | "clipboard" | "file" | "folder" };
  size: number; // CSS px；宿主按设备缩放返回相应图像。
}
export interface IconAsset {
  assetId: string;
  width: number;
  height: number;
  source: "native" | "plugin";
}
export interface AssetInfo {
  id: string;
  mimeType: string;
  byteSize: number;
  width?: number;
  height?: number;
  durationMs?: number;
}
export interface AssetUrl {
  url: string;
  release: Unsubscribe;
}
export interface ImageBytes {
  bytes: Uint8Array;
  mimeType: "image/png" | "image/jpeg" | "image/webp";
}
export type Annotation =
  | { kind: "pen"; points: Point[]; color: string; width: number }
  | { kind: "arrow" | "line"; from: Point; to: Point; color: string; width: number }
  | { kind: "rectangle" | "ellipse"; rect: Rect; color: string; width: number }
  | { kind: "text"; point: Point; text: string; color: string; fontSize: number };
export interface ImageEdit {
  crop?: Rect;
  annotations?: Annotation[];
  redactions?: { rect: Rect; mode: "mosaic" | "solid"; blockSize?: number }[];
}
export interface ExportOptions {
  suggestedName: string;
  format?: "png" | "jpeg" | "webp" | "mp4" | "gif";
}
export interface ExportResult {
  saved: boolean;
  displayPath?: string;
}
```

### 剪贴板类型

```ts
export interface ClipboardContent {
  primary: InputPayload;
  alternatives: InputPayload[]; // 同一次复制的其他语义格式；不把文件格式退化为路径文本。
}
export interface ClipboardHistoryItem {
  id: string;
  content: ClipboardContent;
  preview: string;
  createdAt: number;
  lastUsedAt?: number;
  pinned: boolean;
  snapshotState: "ready" | "saving" | "partial" | "failed";
  snapshotError?: { code: SolErrorCode; message: string };
}
export interface HistoryQuery {
  query?: string;
  kinds?: ("text" | "image" | "file" | "folder")[];
  pinnedOnly?: boolean;
  cursor?: string;
  limit?: number;
}
export interface HistoryPage {
  items: ClipboardHistoryItem[];
  nextCursor?: string;
}
export interface PasteResult {
  pasted: boolean;
  clipboardRestored: boolean;
  reason?: string;
}
```

### 网络与进程类型

```ts
export interface NetworkInterface {
  id: string;
  name: string;
  up: boolean;
  loopback: boolean;
  addresses: {
    address: string;
    family: "ipv4" | "ipv6";
    scope: "global" | "private" | "link-local" | "loopback";
  }[];
}
export interface LocalIpOptions {
  interfaceId?: string;
  family?: "ipv4" | "ipv6";
}
export interface HttpAuth {
  secretField: string;
  placement: "header" | "query" | "form";
  name: string;
  prefix?: string;
}
export interface HttpRequest {
  url: string;
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  headers?: Record<string, string>;
  body?: string | JsonValue;
  auth?: HttpAuth[]; // 宿主凭据注入；请求/错误/日志不回显凭据。
  responseType?: "text" | "json";
  maxResponseBytes?: number;
}
export interface HttpResponse {
  status: number;
  headers: Record<string, string>;
  body: string | JsonValue;
}
export interface ProcessRef {
  pid: number;
  startedAt: string;
}
export interface ProcessEntry extends ProcessRef {
  name: string;
  executableName?: string;
  ports: { port: number; protocol: "tcp" | "udp"; address: string }[];
  portsAvailable: boolean;
  terminationAllowed: boolean;
}
export interface ProcessQuery {
  name?: string;
  port?: number;
}
export type TerminateResult =
  | { terminated: true }
  | { terminated: false; reason: string; manualCommand: string; shell: "powershell" | "posix" };
```

### 捕获与录制类型

```ts
export interface CaptureSource {
  id: string;
  kind: "display" | "window";
  name: string;
  bounds: Rect; // 桌面物理像素，允许负坐标。
  scaleFactor: number;
}
export interface CaptureSelectionRequest {
  sourceId: string;
  mode: "region" | "window" | "display";
  rect: Rect; // 桌面物理像素，由宿主校验后签发 targetId。
}
export interface CaptureSelection {
  targetId: string;
  sourceId: string;
  mode: "region" | "window" | "display";
  rect: Rect;
}
export interface CaptureOptions {
  selection: CaptureSelection;
  includeCursor?: boolean;
}
export interface ScrollCaptureOptions {
  selection: CaptureSelection;
  mode: "auto" | "manual";
  maxHeight?: number;
}
export interface ScrollCaptureState {
  taskId: string;
  state: "capturing" | "stitching" | "completed" | "failed" | "cancelled";
  capturedFrames: number;
  height: number;
  error?: SolErrorCode;
}
export interface AudioDevice {
  id: string;
  name: string;
  kind: "system" | "microphone";
}
export interface AudioTrackOptions {
  enabled: boolean;
  deviceId?: string;
  volume?: number;
}
export interface RecordingOptions {
  selection: CaptureSelection;
  format: "mp4" | "gif";
  fps: number;
  systemAudio: AudioTrackOptions;
  microphone: AudioTrackOptions;
  includeCursor: boolean;
}
export interface RecordingSnapshot {
  taskId: string;
  state: "starting" | "recording" | "paused" | "finalizing" | "completed" | "failed" | "cancelled";
  elapsedMs: number;
  byteSize: number;
  format: "mp4" | "gif";
  systemAudio: AudioTrackOptions;
  microphone: AudioTrackOptions;
  error?: { code: SolErrorCode; message: string };
  resultAssetId?: string;
}
export interface RecordingResult {
  taskId: string;
  asset: AssetInfo;
}
```

### OCR 类型

```ts
export interface OcrBlock {
  id: string;
  text: string;
  bounds: Rect;
  confidence?: number;
}
export interface OcrResult {
  text: string;
  blocks: OcrBlock[];
  language?: string;
}
export interface OcrOptions {
  language?: string;
  region?: Rect;
}
```

### 文件与开发工具类型

```ts
export interface FileSelectOptions {
  mode: "file" | "directory";
  multiple?: boolean;
  access: "read" | "read-write";
}
export interface PluginProjectOptions {
  rootToken: string;
  template: "script" | "ui" | "mixed";
  id: string;
  name: string;
}
export interface ManifestDiagnostic {
  path: string;
  message: string;
  severity: "error" | "warning";
}
```

### files/types.ts

```ts
export interface FilesAPI {
  select(options: FileSelectOptions, call: CallOptions): Promise<PathItem[]>;
  readText(pathToken: string, relativePath: string, options: CallOptions): Promise<string>;
  writeText(
    pathToken: string,
    relativePath: string,
    text: string,
    overwrite: boolean,
    options: CallOptions,
  ): Promise<void>;
  reveal(pathToken: string, options: CallOptions): Promise<void>;
}
```

### notification/types.ts

```ts
export interface NotificationAPI {
  show(notification: { title: string; body: string }, options: CallOptions): Promise<void>;
}
```

### developer/types.ts

```ts
export interface DeveloperAPI {
  createProject(project: PluginProjectOptions, options: CallOptions): Promise<void>;
  register(rootToken: string, origin: string | null, options: CallOptions): Promise<string>;
  validate(rootToken: string, options: CallOptions): Promise<ManifestDiagnostic[]>;
  package(rootToken: string, destinationToken: string, options: CallOptions): Promise<string>;
  reload(pluginId: string, options: CallOptions): Promise<void>;
}
```

### host/types.ts

```ts
export interface HostAPI {
  getInfo(options?: CallOptions): Promise<HostInfo>;
  getCapabilities(features: string[], options?: CallOptions): Promise<CapabilityStatus[]>;
  requestOsPermission(feature: string, options?: CallOptions): Promise<CapabilityStatus>;
  onThemeChange(callback: (theme: ThemeSnapshot) => void): Unsubscribe;
}
```

### commands/types.ts

```ts
export interface CommandsAPI {
  register(handler: string, callback: ActionHandler): Unsubscribe;
  ready(): Promise<void>;
  open(commandId: string, call?: CommandCall, options?: CallOptions): Promise<CommandOpenResult>;
  call(commandId: string, call?: CommandCall, options?: CallOptions): Promise<ActionResult>;
  complete(invocationId: string, result?: ActionResult): Promise<void>;
  fail(invocationId: string, error: SolError): Promise<void>;
}
```

### lifecycle/types.ts

```ts
export interface LifecycleAPI {
  onEnter(callback: (context: InvocationContext) => void | Promise<void>): Unsubscribe;
  onVisibilityChange(callback: (visible: boolean) => void): Unsubscribe;
  onPresentationChange(callback: (presentation: Presentation) => void): Unsubscribe;
  onLeave(callback: (reason: "replaced" | "returned" | "closed" | "disabled") => void): Unsubscribe;
  onDispose(callback: () => void): Unsubscribe;
}
```

### ui/types.ts

```ts
export interface UIAPI {
  setSubInput(options: SubInputOptions | null): Promise<void>;
  onSubInput(callback: (event: SubInputEvent) => void): Unsubscribe;
  toast(options: ToastOptions): Promise<void>;
  confirm(options: ConfirmOptions): Promise<boolean>;
}
```

### window/types.ts

```ts
export interface WindowAPI {
  hide(): Promise<void>;
  show(): Promise<void>;
  close(): Promise<void>;
  detach(): Promise<void>;
  setAlwaysOnTop(value: boolean): Promise<void>;
  pinImage(assetId: string, options?: CallOptions): Promise<{ sessionId: string }>;
}
```

### settings/types.ts

```ts
export interface SettingsAPI {
  get<T extends JsonObject = JsonObject>(options?: CallOptions): Promise<SettingsSnapshot<T>>;
  set<T extends JsonObject>(values: T, options: SettingsWriteOptions): Promise<SettingsSnapshot<T>>;
  reset(options: SettingsWriteOptions): Promise<SettingsSnapshot<JsonObject>>;
  onChange<T extends JsonObject = JsonObject>(
    callback: (snapshot: SettingsSnapshot<T>) => void,
  ): Unsubscribe;
  hasSecret(field: string, options?: CallOptions): Promise<boolean>;
  setSecret(field: string, value: string, options?: CallOptions): Promise<void>;
  getSecret(field: string, options?: CallOptions): Promise<string | null>;
  removeSecret(field: string, options?: CallOptions): Promise<void>;
}
```

### storage/types.ts

```ts
export interface StorageAPI {
  get<T extends JsonValue = JsonValue>(key: string, options?: CallOptions): Promise<T | null>;
  set(key: string, value: JsonValue, options?: CallOptions): Promise<void>;
  remove(key: string, options?: CallOptions): Promise<void>;
  keys(prefix?: string, options?: CallOptions): Promise<string[]>;
}
```

### icons/types.ts

```ts
export interface IconsAPI {
  resolve(request: IconRequest, options?: CallOptions): Promise<IconAsset>;
}
```

### assets/types.ts

```ts
export interface AssetsAPI {
  info(assetId: string, options?: CallOptions): Promise<AssetInfo>;
  read(assetId: string, options?: CallOptions): Promise<Uint8Array>;
  getUrl(assetId: string, options?: CallOptions): Promise<AssetUrl>;
  createImage(image: ImageBytes, options?: CallOptions): Promise<ImageInput>;
  editImage(assetId: string, edit: ImageEdit, options?: CallOptions): Promise<ImageInput>;
  retain(assetId: string): Promise<void>;
  release(assetId: string): Promise<void>;
  export(
    assetId: string,
    exportOptions: ExportOptions,
    options?: CallOptions,
  ): Promise<ExportResult>;
}
```

### clipboard/types.ts

```ts
export interface ClipboardAPI {
  read(options?: CallOptions): Promise<ClipboardContent | null>;
  write(content: ClipboardContent, options?: CallOptions): Promise<void>;
  writeText(text: string, options?: CallOptions): Promise<void>;
  writeImage(assetId: string, options?: CallOptions): Promise<void>;
  writePaths(items: PathItem[], options?: CallOptions): Promise<void>;
  onChange(callback: () => void): Unsubscribe;
  paste(itemId: string, options?: CallOptions): Promise<PasteResult>;
  history: {
    list(query?: HistoryQuery, options?: CallOptions): Promise<HistoryPage>;
    get(itemId: string, options?: CallOptions): Promise<ClipboardHistoryItem | null>;
    remove(itemIds: string[], options?: CallOptions): Promise<void>;
    pin(itemId: string, pinned: boolean, options?: CallOptions): Promise<void>;
    onChange(callback: () => void): Unsubscribe;
  };
}
```

### network/types.ts

```ts
export interface NetworkAPI {
  interfaces(options?: CallOptions): Promise<NetworkInterface[]>;
  getLocalIp(selection?: LocalIpOptions, options?: CallOptions): Promise<string>;
}
```

### browser/types.ts

```ts
export interface BrowserAPI {
  open(url: string, options?: CallOptions): Promise<void>;
}
```

### http/types.ts

```ts
export interface HttpAPI {
  request(request: HttpRequest, options?: CallOptions): Promise<HttpResponse>;
}
```

### process/types.ts

```ts
export interface ProcessAPI {
  list(query?: ProcessQuery, options?: CallOptions): Promise<ProcessEntry[]>;
  terminate(
    process: ProcessRef,
    mode?: "graceful" | "force",
    options?: CallOptions,
  ): Promise<TerminateResult>;
}
```

### system/types.ts

```ts
export interface SystemAPI {
  run(action: "lock" | "sleep" | "empty-recycle-bin", options?: CallOptions): Promise<void>;
}
```

### screen/types.ts

```ts
export interface ScreenAPI {
  sources(options?: CallOptions): Promise<CaptureSource[]>;
  select(
    mode: "region" | "window" | "display",
    options?: CallOptions,
  ): Promise<CaptureSelection | null>;
  createSelection(
    selection: CaptureSelectionRequest,
    options: CallOptions,
  ): Promise<CaptureSelection>;
  capture(capture: CaptureOptions, options?: CallOptions): Promise<ImageInput>;
  pickColor(assetId: string, point: Point, options?: CallOptions): Promise<Color>;
  scroll: {
    start(capture: ScrollCaptureOptions, options?: CallOptions): Promise<ScrollCaptureState>;
    get(taskId: string, options?: CallOptions): Promise<ScrollCaptureState>;
    finish(taskId: string, options?: CallOptions): Promise<ImageInput>;
    cancel(taskId: string): Promise<void>;
    onProgress(taskId: string, callback: (state: ScrollCaptureState) => void): Unsubscribe;
  };
  record: {
    devices(options?: CallOptions): Promise<AudioDevice[]>;
    start(recording: RecordingOptions, options?: CallOptions): Promise<RecordingSnapshot>;
    getCurrent(options?: CallOptions): Promise<RecordingSnapshot | null>;
    get(taskId: string, options?: CallOptions): Promise<RecordingSnapshot>;
    setAudio(
      taskId: string,
      tracks: { systemAudio: AudioTrackOptions; microphone: AudioTrackOptions },
    ): Promise<RecordingSnapshot>;
    setAnnotations(taskId: string, annotations: Annotation[]): Promise<void>;
    pause(taskId: string): Promise<RecordingSnapshot>;
    resume(taskId: string): Promise<RecordingSnapshot>;
    stop(taskId: string, options?: CallOptions): Promise<RecordingResult>;
    cancel(taskId: string): Promise<void>;
    onProgress(taskId: string, callback: (state: RecordingSnapshot) => void): Unsubscribe;
  };
}
```

### ocr/types.ts

```ts
export interface OcrAPI {
  recognize(assetId: string, ocr?: OcrOptions, options?: CallOptions): Promise<OcrResult>;
}
```

### log/types.ts

```ts
export interface LogAPI {
  debug(message: string, fields?: JsonObject): void;
  info(message: string, fields?: JsonObject): void;
  warn(message: string, fields?: JsonObject): void;
  error(message: string, fields?: JsonObject): void;
}
```

### 公共聚合接口

```ts
export interface SolAPI {
  files: FilesAPI;
  notification: NotificationAPI;
  developer: DeveloperAPI;
  host: HostAPI;
  commands: CommandsAPI;
  lifecycle: LifecycleAPI;
  ui: UIAPI;
  window: WindowAPI;
  settings: SettingsAPI;
  storage: StorageAPI;
  icons: IconsAPI;
  assets: AssetsAPI;
  clipboard: ClipboardAPI;
  network: NetworkAPI;
  browser: BrowserAPI;
  http: HttpAPI;
  process: ProcessAPI;
  system: SystemAPI;
  screen: ScreenAPI;
  ocr: OcrAPI;
  log: LogAPI;
}
export declare const sol: SolAPI;
```

## 8. 验收

- ui 程序调用：complete 返回满足 resultSchema 的 data；非法结果拒绝提交，fail/取消/超时/页面销毁使调用方收到错误；重复提交不重复完成，旧 invocation 不能终结新调用。
- 自定义选区：overlay 提交合法来源与物理矩形后可截图/录屏；越界、失效来源、伪造或跨会话句柄及未授权调用均拒绝。

公共类型通过严格编译只证明签名自洽，不证明宿主实现。实现验收还需：script 与 ui 指令握手、script 进程超时/取消/崩溃清理、ui 的 embedded/detached/overlay 三形态、Header 与页面分离、overlay 自定义截图/录屏 UI 与宿主覆盖层边界、方法/schema/权限枚举对照、未授权与跨会话调用、迟到响应、订阅清理、动态命令删除、文件快照回贴、捕获、拼接、OCR 与图像合成、MP4/GIF/双音源和任务恢复。每个 capability 只有对应平台通过真实流程才返回 supported=true。

技术依据和接入见 [Tauri](./reference/tauri.md)、[原生服务](./07-技术栈使用指南.md#33-原生服务与能力状态)；宿主与数据职责见 [02](./02-技术架构设计.md)、[05](./05-数据与同步.md)。

### 图片输入的性能约束

剪贴板采集与应用图标提取在后台执行。采集先检查格式是否存在，不对缺失格式触发系统读取重试；轮询和手动粘贴按操作系统剪贴板版本共用一次采集。图片原始压缩数据和图片文件直接保存，缩略图从已解码像素生成，不进行 PNG 编码后再解码；PNG / JPEG / WebP 等实际 MIME 必须保持一致。有效快照仍引用的缓存不可由单次胶囊移除直接删除；复制内容在处理期间变化时丢弃旧结果并释放未交付资源。
