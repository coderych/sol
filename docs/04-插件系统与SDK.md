# 插件系统与 SDK

插件由清单、指令、配置和资源组成。每条指令通过 `type: script | ui` 选择运行环境，同一插件可同时提供无界面操作和页面功能：

- `script` 指令声明 `runtime` 与 `handler`，在宿主创建的独立 QuickJS 进程内运行，无业务页面和 Header；返回即完成。
- `ui` 指令声明 `entry`，在受控 WebView 中运行；`presentation` 支持 embedded、detached、overlay。

插件元数据、配置、权限和分发保持统一。原生能力由 Rust 提供；ui 前端不限框架，script 不提供 DOM、Node、任意文件系统或网络访问。

当前 `@sol/sdk` 导出 `host`、`commands`、`lifecycle`、`ui`、`window`、`settings`、`storage`、`files`、`developer`、`notification`、`icons`、`assets`、`clipboard`、`network`、`http`、`process`、`workspace`、`system`、`ocr`、`log`、`screen`、`input`、`schedule`、`search`。`screen.*`（截图、滚动长图与录屏）、`input.*`（输入监听与模拟）、`schedule.*`（定时任务）、`search.*`（动态搜索建议）与 `workspace.*`（编辑器最近工作区）均已导出并随官方插件（含 `com.sol.screenshot` 与 `com.sol.screen-recorder`）提供；`browser.open` 已移除，外部链接由 `system.openUrl` 替代。窗口支持清单级 `window` 配置与运行时窗口状态、边界、系统按钮、Header 显隐和固定控制。

## 阅读导航

- [清单与匹配](#2-清单)
- [配置与权限](#3-配置与权限)
- [会话与任务](#4-会话完成与任务)
- [开发与分发](#5-开发与分发)
- [SDK API 契约](#sdk-api)
- [SDK 类型定义](#sdk-types)
- [验收](#8-验收)

## 1. 设计边界

- 搜索阶段读取已校验的命令元数据，只产生候选；复制、网络查询、结束进程、屏幕捕获与录屏等副作用必须在确认之后执行。
- `script`：确认后在独立插件进程中执行 handler，无业务页面和 Header。每次顶层调用新建进程，handler 返回即完成；顶层调用成功后默认隐藏启动器，显式 `afterSuccess: "keep"` 保留启动器，失败保留并反馈。
- `ui`：建立隔离页面会话，`presentation` 为 `embedded`、`detached` 或 `overlay`。`embedded` 在主窗口内容区；`detached` 使用独立窗口与子 WebView；`overlay` 是宿主创建的无 Header 悬浮窗口，只渲染插件提供的内容。
- `overlay` 供捕获/录制类 ui 使用（如官方截图与录屏插件）。宿主仍决定窗口边界、DPI、焦点、Esc、超时和销毁，插件不能创建任意透明窗口或后台常驻覆盖层。
- 窗口外观由清单 `window.header` 与 `window.chrome` 控制：`header` 为 `host` 或 `none`；`chrome` 为 `host`（宿主按钮）、`system`（系统标题栏/红绿灯）或 `none`（无窗口按钮）。`chrome: "none"` 必须配合 `header: "none"`，embedded 只允许宿主 Header 和宿主按钮。
- 插件只能通过框架无关的 `@sol/sdk` 请求系统能力。`ui` 指令可用 Vue、React、Svelte、原生 JavaScript 等构建本地 HTML/JS/CSS，不要求依赖 `@sol/ui`；`script` 指令只运行自包含 JS bundle，不加载 HTML/CSS。
- 官方 `ui` 指令使用 Vue 和 `@sol/ui`。第三方可自行实现内容区，但须遵循宿主 Header、主题、键盘和滚动协议。`script` 指令不绘制界面，进度、Toast、确认框等由宿主在调用场景反馈。
- 插件包不携带任意原生可执行文件，不直接获得 Node、shell、任意文件系统、数据库连接或全局窗口管理能力。`script` 运行时由宿主提供，不等同于系统 Node；`ui` 页面运行在受控 WebView。
- 账号与数据同步是宿主能力，不进入插件 SDK。插件不能读取账号身份、token 或触发云端同步；插件配置与 KV 的跨设备同步由宿主按 schema、版本与配额执行，协议见 [05](./05-数据与同步.md)。

公共类型、清单 schema 与纯搜索逻辑在 core 内分模块维护，统一从 `@sol/core` 导入；业务逻辑归属见 [02](./02-技术架构设计.md#11-业务逻辑归属)，不创建独立 `shared` 包。参数、权限、返回值与错误见本文 [SDK API 契约](#sdk-api)，完整声明见 [SDK 类型定义](#sdk-types)。

## 2. 清单

`sol.plugin.json` 描述插件元数据、配置、指令、权限与兼容边界。settingsSchema（表单字段 DSL）、argsSchema、resultSchema 均为内联 JSON 对象；默认值由 settingsSchema 中字段的 value 生成，不再单独声明；package.json、tsconfig 仅用于开发构建。

清单只保留插件自身 `version` 一个版本号，与唯一兼容门禁 `engines.sol`；不再支持 `schemaVersion`、`apiVersion`、`settingsVersion`、`minHostVersion`，旧字段会被 schema 直接拒绝并提示删除。

```json
{
  "id": "com.example.toolbox",
  "version": "0.1.0",
  "engines": { "sol": "^0.1.0" },
  "name": "t:name",
  "description": "t:description",
  "icon": "public/icon.png",
  "languages": {
    "zh-CN": {
      "name": "工具箱",
      "description": "复制输入与查看内容",
      "command.copyInput": "复制输入",
      "command.inspect": "查看输入"
    },
    "en-US": {
      "name": "Toolbox",
      "description": "Copy and inspect input",
      "command.copyInput": "Copy Input",
      "command.inspect": "Inspect Input"
    }
  },
  "settingsSchema": {
    "fields": [{ "key": "prefix", "type": "input", "label": "复制前缀" }]
  },
  "commands": [
    {
      "code": "copy-input",
      "name": "t:command.copyInput",
      "type": "script",
      "runtime": "dist/actions.js",
      "handler": "copyInput",
      "matches": [
        {
          "type": "keyword",
          "value": "copy",
          "mode": "prefix"
        },
        { "type": "text", "minLength": 1 }
      ],
      "afterSuccess": "hide"
    },
    {
      "code": "inspect",
      "name": "t:command.inspect",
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
        { "type": "text", "minLength": 1 }
      ]
    }
  ],
  "permissions": ["clipboard:write"]
}
```

| 字段                                     | 约束                                                                                                                                                                                                                                                       |
| ---------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id` / `name` / `version`                | 稳定反向域名 ID、本地化显示名、SemVer；官方插件统一从 `0.1.0` 开始，同 ID 不从另一市场源静默替换                                                                                                                                                           |
| `engines.sol`                            | 必填的 Node.js 范围字符串（`^`、`~`、`>=`、`<`、`\|\|`、空格/逗号 AND）；唯一宿主 SDK 兼容门禁，官方插件写 `"^0.1.0"`                                                                                                                                      |
| `description` / `icon`                   | 本地化描述与真实包内图像资产；图标为相对路径                                                                                                                                                                                                               |
| `changelog`                              | 可选本地化更新日志，最多 20000 字符；随清单进入已安装摘要与市场报价，详情页按版本展示                                                                                                                                                                      |
| `languages`                              | 1–16 种语言的顶层翻译表，每语言 1–1024 个键；`name`、`description`、`changelog`、`command.name`、`window.title` 等用 `t:键` 引用                                                                                                                           |
| `commands[].code` / `name`               | 插件内唯一稳定 code 与本地化显示名，全局 ID 为 `<pluginId>:<code>`                                                                                                                                                                                         |
| `commands[].type`                        | 必填 `script` 或 `ui`，决定该条指令的运行环境                                                                                                                                                                                                              |
| `commands[].icon`                        | 可选包内资产，默认使用插件图标                                                                                                                                                                                                                             |
| `commands[].runtime` / `handler`         | script 必填，指向包内自包含 JS bundle 和其注册处理函数；ui 不使用                                                                                                                                                                                          |
| `commands[].entry`                       | ui 必填的包内 HTML 入口；script 不使用                                                                                                                                                                                                                     |
| `commands[].presentation`                | ui 默认 embedded，可选 detached、overlay；script 不使用                                                                                                                                                                                                    |
| `commands[].window`                      | ui 可选窗口配置：尺寸/最小尺寸、center、resizable、alwaysOnTop、transparent、ignoreCursorEvents、minimizeTo、contextMenu、header、chrome、title；embedded 只允许宿主 Header 和宿主按钮；embedded 声明 center 时宿主把主窗口垂直居中，detached 在创建时居中 |
| `commands[].instance`                    | ui 默认 single，embedded/detached 可选 multiple，overlay 仅 single                                                                                                                                                                                         |
| `commands[].detachable`                  | embedded 或 detached 可配置，默认 false；detached 配置后允许「取消分离」回主窗口                                                                                                                                                                           |
| `commands[].afterSuccess`                | 仅 script，默认 hide，可选 keep；程序调用不隐藏调用方                                                                                                                                                                                                      |
| `commands[].matches`                     | 可选声明式规则数组；省略时仅名称检索，不自动执行                                                                                                                                                                                                           |
| `commands[].argsSchema` / `resultSchema` | 可选参数/结果 schema，公开程序调用时必须声明                                                                                                                                                                                                               |
| `settingsSchema`                         | 可选表单字段 DSL（`fields` 数组），缺省为 `{ "fields": [] }`；不再有 `settingsSchema.languages`，翻译统一读取清单顶层 `languages`                                                                                                                          |
| `settingsEntry`                          | 可选包内设置 HTML，作为独立 ui 设置会话；与指令类型无关                                                                                                                                                                                                    |
| `permissions`                            | 插件能力与 scope 声明；实际调用仍须授权并验证资源归属                                                                                                                                                                                                      |

`engines.sol` 比较的对象是宿主插件桥接协议版本 `HOST_SDK_VERSION`（当前 `0.1.0`），不是 Tauri 应用版本，也不是 `@sol/sdk` 包元数据。安装预览不匹配返回 `INCOMPATIBLE_SDK` 并拒绝；市场刷新跳过不兼容报价；已安装但不匹配的插件仍显示在插件管理器，运行时强制禁用且不进入搜索，启用时返回 `INCOMPATIBLE_SDK`，可卸载或安装兼容版本。错误消息包含所需范围与当前版本。

本地化字段支持两种写法：直接对象 `{ "zh-CN": "…", "en-US": "…" }`，或纯字符串 `"t:键"` 在清单顶层 `languages` 表解析；`matches` 关键词不翻译，插件应同时提供中英文关键词。`t:` 解析顺序为当前语言精确匹配 → 主语言 → `zh-CN` → `en-US` → 任意非空；缺失键在加载时被拒绝并指出字段路径。

detached/overlay 指令可声明窗口配置：

```json
"window": {
  "width": 760,
  "height": 520,
  "minWidth": 480,
  "minHeight": 360,
  "center": true,
  "resizable": true,
  "alwaysOnTop": false,
  "transparent": false,
  "ignoreCursorEvents": false,
  "minimizeTo": "tray",
  "contextMenu": [
    { "type": "item", "id": "open-project", "label": "打开最近项目" },
    { "type": "separator" },
    { "type": "item", "id": "clear-cache", "label": "清空缓存" }
  ],
  "header": "host",
  "chrome": "system",
  "title": "示例窗口"
}
```

`header: "none"` 时插件自绘 Header；`chrome: "system"` 使用系统标题栏/按钮，`chrome: "none"` 仅用于 overlay 且要求 `header: "none"`。`minimizeTo` 可选 `taskbar` 或 `tray`，省略时使用任务栏。选择 `tray` 后，窗口创建时即准备托盘图标并隐藏任务栏入口；恢复窗口后图标继续保留且不回到任务栏，直到窗口会话结束。系统托盘菜单按 Tauri `Menu`/`MenuItem` 模型配置任意唯一 ID、标签和分隔线；点击自定义项后宿主向页面推送 `context-menu` 事件，payload 为 `{ id, event: "click" }`。省略 `contextMenu` 时使用宿主默认的显示、关闭菜单，显式空数组表示不显示右键菜单。

```ts
const unsubscribe = sol.window.onContextMenu(({ id, event }) => {
  if (event === "click" && id === "open-project") {
    void sol.window.show();
  }
});
```

宿主设置可为每条支持最小化的插件指令单独覆盖 `minimizeTo`，保存在 `commandPreferences[commandId].minimizeTo`。值不是 `inherit` 时优先于清单，`inherit` 或不存在时使用该指令的 `window.minimizeTo`。只有 detached，或 embedded 且 `detachable: true` 的 UI 指令会出现在该设置中；overlay、普通 embedded 等不能独立最小化的指令不显示最小化位置配置。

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

配置数组每项包含稳定 `id`、`name` 与可选 `matches`；宿主将模板规则和配置项规则合并为 OR 候选规则，并始终为配置项名称补一条 `fuzzy` 关键词，因此模板声明内容规则后仍可按名称检索；未声明任何规则时沿用名称检索。宿主使用 `<pluginId>:<templateCode>:<itemId>` 生成 commandId，仅投影匹配所需元数据；业务字段留在插件配置中，`variantId` 将命中的配置项 ID 交给 handler。ui 模板的每个配置项仍映射到同一页面入口与 presentation，不能改变模板声明的指令类型或绕过权限。模板可声明 `iconFrom: "url"`：宿主由配置项的 `url` 推导 `{scheme}://{host}{port}/favicon.ico` 作为指令图标，非 http(s) 地址或缺少 url 时回退默认图标；模板显式声明 `icon` 时以其为准。

命令启用/禁用统一归宿主 `commandPreferences[commandId]`；停用后移除搜索候选并注销快捷键，改名不改变 ID，删除配置项使对应命令 ID 失效。保存配置后，Rust 原子刷新有效命令投影，core 不解释业务配置。

## 3. 配置与权限

每个插件拥有独立配置，同包的 script 与 ui 指令共用配置。普通值按插件 ID 存 JSON；key 存系统凭据，不写回插件包。schema 表单支持常见对象/数组/枚举/基础类型；插件可用 settingsEntry 提供复杂布局，独立设置会话不影响 script 指令的运行环境。两种入口都通过同一 `sol.settings` 服务校验与保存。

- 设置声明使用 `settingsSchema.fields` DSL；宿主加载时编译成 draft 2020-12 JSON Schema 用于保存校验，并按 DSL 渲染表单。字段的 `value` 生成默认文档，安装前验证。
- `password` 字段由宿主编译为凭据；普通配置、onChange、导出、同步不返回 key。嵌套凭据使用稳定字段路径，如 `service.token`；列表项凭据使用 `<列表路径>.<项 ID>.<字段>`，如 `providers.abc-1.apiKey`。
- 同步由宿主执行：普通配置与 KV 可逐项跨设备同步，凭据、`secretRefs` 与标记值永不进入同步载荷；插件没有同步 API，也不能自行上传配置。目标设备版本不兼容时保留本地配置，不运行插件自定义迁移脚本。
- `settings.set` 替换完整普通 values，要求 expectedRevision；冲突重读，失败不发布内存快照。
- 配置文档固定 4 个字段：`pluginId`、`revision`、`values`、`secretRefs`；不再有 `settingsVersion`。revision 只在 values 或 secretRefs 变化时递增。
- 旧形状、缺字段或值不符合当前 schema 的配置在 `config::load`/`config::prepare` 时不迁移，记录 warning 后按默认值重建并立即持久化，同时清理旧凭据引用。严格的 `config::read` 仍用于完整性校验，不充当兼容层。
- endpoint 不能因编辑配置获得额外网络权；使用由声明 originSetting 指向的配置地址时，新增或更改 origin 需要明确授权。只授权受限路径，每次请求及重定向重新校验。
- `scopes.http` 每项选择 `origin` 或 `originSetting`，后者指向静态普通字符串字段，或带稳定 ID 的列表字段（`providers[].baseUrl`），可存完整服务 URL；授权保存其实际 scheme/host/port。`paths` 区分大小写，支持精确路径（如 `/v1/query`）或末尾 `/*` 的子路径（如 `/v1/*`）；`/*` 覆盖全部路径。拒绝点路径、编码分隔符及歧义的重复编码，不支持其他通配符。安装预览显示实际地址和路径；配置 origin 变化后从插件管理重新确认，取消或授权期间地址再次变化都保留旧授权。
- 原生操作系统权限与插件授权分开。已授予 screen:record 不等于 macOS 屏幕录制或麦克风权限已满足。

插件桥从实际调用来源确定身份，不信任请求里的 pluginId 或 sessionId。`ui` 从实际 WebView、当前来源和会话映射识别；`script` 从宿主创建的 helper 进程句柄识别，进程创建时绑定插件 ID、session 与 invocation。Tauri Capability 只给予隔离 WebView `plugin_bridge` 入口；script 不加载 WebView、不获得 Tauri IPC，只通过宿主提供的 stdin/stdout 桥通信。细粒度能力由 Rust 桥逐次校验。宿主自定义命令纳入 AppManifest ACL，不能把主窗口的高权限授予其所有子 WebView。技术依据见 [Tauri 参考](./reference/tauri.md)。

### 3.1 设置表单渲染扩展

设置页直接按 `settingsSchema.fields` 渲染，字段在数组中的顺序即界面顺序；宿主加载时把 DSL 编译成 JSON Schema 做保存校验，插件作者不需要写 JSON Schema：

```json
"settingsSchema": {
  "fields": [
    { "key": "target", "type": "select", "label": "目标语言", "span": 12, "value": "zh-CN",
      "options": [
        { "label": "简体中文", "value": "zh-CN" },
        { "label": "英语", "value": "en" }
      ] },
    { "key": "activeProvider", "type": "input", "hidden": true, "value": "" },
    { "key": "providers", "type": "list", "label": "供应商", "addLabel": "添加供应商", "maxItems": 32,
      "item": { "title": "供应商", "fields": [
        { "key": "name", "type": "input", "label": "名称", "maxLength": 40 },
        { "key": "format", "type": "select", "label": "接口格式", "value": "openai",
          "options": [
            { "label": "OpenAI 兼容", "value": "openai" },
            { "label": "Anthropic", "value": "anthropic" }
          ] },
        { "key": "baseUrl", "type": "input", "label": "BaseURL" },
        { "key": "model", "type": "input", "label": "模型" },
        { "key": "apiKey", "type": "password", "label": "API Key" }
      ] } }
  ]
}
```

字段类型与属性：

| type                 | 说明与可用属性                                                                      |
| -------------------- | ----------------------------------------------------------------------------------- |
| `input`              | 单行文本；`value` 默认空串，`minLength` / `maxLength`                               |
| `number` / `integer` | 数字输入；`value` 默认 0 或最小值，`min` / `max` / `step`                           |
| `boolean`            | 开关；`value` 默认 false                                                            |
| `select`             | 下拉；必填 `options: [{ label, value }]`，`value` 默认第一项，保存的是 `value` 原值 |
| `password`           | 凭据，存系统凭据库；不允许 `value`、`hidden` 或 `required`                          |
| `list`               | 可增删的卡片列表；必填 `item.fields`，`maxItems` 默认 32，`addLabel` 为添加按钮文案 |
| `object`             | 嵌套分组；`fields` 子字段，支持嵌套凭据                                             |

通用属性：`key`（必填，字母/数字/`-`/`_`，同级唯一）、`label`、`description`、`span`（1–12 栅格，默认整行）、`hidden`（不渲染但随配置保存）、`required`、`value`（默认值）。

`label`、`description`、`addLabel`、`item.title`、`options[].label` 支持两种写法：

```json
"label": "目标语言"
"label": { "zh-CN": "目标语言", "en-US": "Target language" }
```

语言对象最多 16 项，键为 `en`、`en-US` 这类语言标记，值为非空文案。宿主按当前界面语言解析：精确匹配 → 主语言（如 `en`）→ `zh-CN` → `en-US` → 第一个非空文案；普通字符串继续对所有语言生效。宿主渲染的插件设置文案不经过插件页面，因此切换界面语言后无需重新加载插件。

翻译表统一声明在清单顶层 `languages`，设置字段用 `t:键` 引用；`settingsSchema.languages` 已移除，宿主投影设置表单时把顶层表合并进 `settingsForm.languages`：

```json
"languages": {
  "zh-CN": { "target.label": "目标语言", "providers.add": "添加供应商" },
  "en-US": { "target.label": "Target language", "providers.add": "Add provider" }
},
"settingsSchema": {
  "fields": [
    { "key": "target", "type": "input", "label": "t:target.label" },
    { "key": "providers", "type": "list", "addLabel": "t:providers.add",
      "item": { "fields": [{ "key": "name", "type": "input", "label": "t:target.label" }] } }
  ]
}
```

`t:` 查表顺序：清单 `languages` 表的精确语言 → 主语言 → `zh-CN` → `en-US` → 第一个包含该键的语言；设置表单仍保留宿主界面词典兜底，避免配置页出现空白。`label`、`description`、`addLabel`、`item.title`、`options[].label` 都支持 `t:`，翻译表每个语言最多 1024 个键，单条文案最多 20000 字符。语言切换后宿主重新投影 `commands` 并发出 `plugins:changed`，无需重新加载插件包。

规则：

- 未知属性、未知类型、重复 key、越界 span 都会在加载清单时拒绝。
- `list` 每项自动带宿主生成的稳定 `id`（界面新增时生成，唯一且只允许字母/数字/`-`/`_`）；凭据路径为 `列表 key.<id>.<字段>`，增删或重排不会串用密钥。
- `originSetting` 用 `providers[].baseUrl` 引用列表项字段，宿主按实际配置逐项展开网络范围，解析上限 64 项。

## 4. 会话、完成与任务

### 4.1 运行时握手

宿主 SDK 版本、Tauri 应用版本与 `@sol/sdk` 包版本是三个独立维度。清单 `engines.sol` 是唯一的兼容门禁，比较对象为宿主插件桥接协议版本 `HOST_SDK_VERSION`（当前 `0.1.0`）；`packages/sdk` 的 `package.json.version` 只是包元数据，不参与门禁。SDK 握手不再发送或校验 `apiVersion`：`commands.ready` 只完成注册确认。安装预览、市场刷新与运行时加载共用同一 `check_engines`，不匹配时分别拒绝安装、跳过报价、以禁用行展示并要求启用时返回 `INCOMPATIBLE_SDK`。

`host.getInfo()` 返回 `sdkVersion`（桥接协议版本，即 `engines.sol` 比较对象）、`hostVersion`（Tauri 应用版本，仅诊断）与 `locale`，不返回 `apiVersion`。新增可选能力先用 `host.getCapabilities()` 探测；缺失时禁用对应功能或提示升级。`host.onLocaleChange(callback)` 仅 ui 会话可用，订阅会话的 `locale` 事件；script 在每次调用开始时读取 `getInfo().locale`。`InvocationContext` 同时携带 `locale`。不能把版本一致视作权限授予，也不能把未支持能力伪装为成功。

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

宿主负责 Header、原生窗口外观、内容可用矩形和 内嵌插件的手动返回（按停留时长退栈或隐藏，无来路时退回搜索）；插件负责内容区内的 padding / gap。分离窗口的 Esc 只最小化窗口并收起菜单/页面弹层，覆盖层的 Esc 只收起弹层，两者都不关闭窗口或取消分离（见 4.2 末尾）。`header: "host"` 时宿主绘制 Header；`header: "none"` 时插件自绘 Header 并负责内容安全区。`chrome: "host"` 时外壳绘制 1px 边框、采用 12px 自定义圆角并关闭系统阴影；`chrome: "system"` 时使用系统标题栏和原生窗口按钮，宿主不再绘制圆角或窗口按钮；`chrome: "none"` 仅用于 overlay。插件可以直接复用 `@sol/ui`，页面以 `ScrollArea` 提供滚动，不显示浏览器原生滚动条。宿主为窗口边框保留内容 WebView 左右与底部的 2px 内距，overlay 顶部同样保留 2px；系统 Chrome 的 macOS 红绿灯安全区通过会话 `insets` 提供。

**主题预注入。** 宿主在创建 ui WebView 时把原生背景色设为当前 `--background` 的实色值，并在插件入口执行前向 document 根元素写入完整主题令牌和 `.dark` 状态；插件样式与入口脚本在其后加载，首帧和未绘制区域不能露出 WebView 默认底色。`--background`、`--card`、`--foreground`、`--border` 等令牌只由宿主写入，插件页面通过 `var()` 消费；不得在 `html`、`body`、根挂载点或铺满视口的容器上设置与宿主不一致的页面底色，也不得用 `!important` 覆盖注入变量。主题切换时宿主同时更新原生背景色与根元素状态，不重载页面、不丢失页面状态；`overlay` 的底色由宿主按捕获场景决定（允许透明），插件不得自行设置窗口底色。

当前实现从 `packages/ui/src/styles/index.css` 读取根、深色与 Tailwind 令牌声明，包含字体、颜色、别名及尺寸；原生背景色由同一份 `--background` 派生。document-start 初始化在根元素可用时写入令牌，再加载插件入口；设置确认后更新所有普通、分离、设置、overlay 与隐藏预创建页面，并通过 `host.onThemeChange` 发送变化后的快照，相同快照不重复通知。`system` 读取主窗口的系统主题，原生 ThemeChanged 事件刷新页面；`host.getInfo` 使用相同解析。overlay 目前采用宿主实色背景，捕获场景的透明底色随捕获服务接入。

分离窗口按物理坐标处理 DPI，独立 Header 仅显示插件名。插件页面不提供右键宿主菜单，右键只阻止 WebView 默认菜单；Header 右侧按可用性显示固定、分离/取消分离与插件设置按钮。插件设置按钮调用 `plugin_control` 的 `plugin-settings`：存在 `settingsEntry` 时打开或复用独立设置页，否则打开插件管理的设置标签。分离后的 embedded 页面提供“取消分离”，将同一内容 WebView 移回主窗口，保留 session、invocation、草稿和滚动位置；同时关闭该插件的自动分离偏好，避免立即再次分离。直接声明 detached 的指令不提供收回。独立外壳保持透明背景与完整 1px 边框，采用 12px 自定义圆角且关闭系统阴影；Windows 使用按 DPI 缩放的原生圆角区域，在尺寸与缩放变化时更新，最大化时清除区域。

菜单重新加载创建新 session、invocation、内容 WebView 与独立外壳，保留查询、输入、参数和展示形态，页面草稿清空，不追加 usage。图片资产重新复制并转授，文件路径复核真实对象后签发新的只读令牌，旧会话授权撤销；独立窗口保留位置、客户区尺寸和置顶。新页完成 ready/onEnter 握手后才替换旧页，失败或超时清理新页并保留旧页与草稿。overlay、script 和图片置顶窗口不提供重新加载。活动任务与未保存结果的重载保护随任务服务接入。

Header 的“插件设置”按钮复用独立 settingsEntry 会话；未声明入口时打开已安装插件中的本插件 schema 表单。“宿主设置”复用已有内嵌/独立设置策略。这些入口不执行指令或增加 usage，事件与控制命令仍验证当前会话和所属外壳。

`sessionId` 表示页面或一次 script 调用，`invocationId` 表示一次明确调用。`embedded` 默认按 commandId 复用，已分离时再次调用显示并激活原窗口；无输入保留内容，有新输入取消旧 invocation 并发送新 onEnter。旧响应、旧 complete 和旧能力请求不能覆盖新调用；插件在异步渲染前也检查 signal。

`embedded` 分离迁移同一内容 WebView 和 session，不重复执行业务。必须先真实验证 Tauri 子 WebView 的嵌入/reparent/焦点/叠层；失败保留原面板。不用复制第二个页面冒充状态保留。`detached` 指令直接创建独立窗口；需要同时保留多个内容窗口的指令显式声明 `multiple`。

**overlay 与媒体 SDK。** `overlay` 是宿主创建的无 Header 悬浮窗口，用于截图选区、标注工具栏或录屏控制条（已由 `com.sol.screenshot` 与 `com.sol.screen-recorder` 使用）。宿主决定窗口边界、显示器与 DPI、置顶、焦点、Esc、超时和销毁；插件不能改变窗口层级、创建任意透明窗口或后台常驻。屏幕像素、目标选择、捕获和录制任务通过已导出的 `screen.*` 由宿主提供；UI 关闭或崩溃时，宿主保留录制任务和托盘恢复入口。

ui 页面的 ready/onEnter 接收成功后记录一次使用；后续复制、分离不重复计数。`commands.complete(invocationId, result?)` 表示业务成功结束，页面保持打开。

隐藏保留页面和任务，但会话不可见且空闲达到 `pluginSessionIdleMinutes`（默认 10 分钟，0 表示不回收）时由宿主销毁；×/返回搜索隐藏并保留会话，由保活时长回收。独立 Header、固定按钮、更多菜单、拖拽窗口按钮由宿主统一实现；`chrome: "system"` 时窗口按钮由系统提供，插件只配置子输入，不绘制重复 Header。`header: "none"` 时插件自绘 Header，并使用 `insets` 避开系统红绿灯。`overlay` 不显示普通 Header，关闭/取消只由宿主提供的覆盖层控制（显式关闭）完成，Esc 为 no-op。

**会话空闲回收。** 计时仅在会话不可见且无进行中 invocation、阻塞确认框或原生任务时运行；最小化窗口视为用户保留，不进入空闲回收。分离窗口与嵌入页面使用同一规则：关闭按钮/隐藏动作收起窗口后开始计时，最小化不回收。恢复显示、再次调用与分离迁移重置计时，隐藏页面的普通 bridge 请求不重置，插件不能通过轮询保活。超时后宿主先发送 dispose 并给予短暂宽限，再关闭 WebView 与 session；未完成的跨插件调用按取消结束，迟到响应与旧 session 请求返回 INVALID_CONTEXT。回收会丢失页面状态、草稿与异步结果，再次打开创建新会话并重新握手。活动原生任务不随会话销毁，任务结束后若会话仍不可见再重新计时。overlay、独立设置窗口与 script 进程不受该设置影响；该字段只由宿主设置控制，插件清单不能声明或覆盖。设置即时生效：调低后已超期会话在下一轮回收，调高不恢复已销毁会话。

**每插件行为。** 宿主为每个插件保存 `autoDetach`（自动分离窗口）、`launchAtStartup`（跟随启动）与 `sessionIdleMinutes`（保活时长），属于宿主偏好而不是插件配置；SDK 不暴露，插件清单不能声明或覆盖。两个开关默认关闭，`sessionIdleMinutes` 默认 `"inherit"` 跟随全局 `pluginSessionIdleMinutes`（全局 0 表示不回收），也可为 `"immediate"`（页面隐藏后立即回收）或 1–1440 分钟。自动分离仅对 embedded 且 detachable 的 ui 指令生效，打开时复用已有会话或新建会话，并直接以分离窗口显示；跟随启动只对 ui 指令生效，宿主启动时最多预创建一个隐藏会话（优先最近使用的启用 ui 指令，否则第一条启用且 embedded、single 的 ui 指令），不显示、不发送 onEnter、不记录使用，首次显示前不参与空闲回收。预创建不等于允许后台执行：首次 onEnter 前除生命周期注册、commands.ready、host.getInfo 与 settings.get 外，业务与副作用 API 返回 INVALID_CONTEXT。script 指令不显示这些设置，仍按调用创建和销毁。Header 更多菜单与已安装插件卡片编辑同一份偏好，修改即时生效。

在编辑器中可用 `await sol.window.create()` 新建空白窗口，或用 `await sol.window.create({ args: { file: "notes.md" } })` 传入当前指令声明的参数。若需绑定当前调用，可在第二个参数传入 `{ invocationId, signal }`。无需额外指令或 `commands:call` 权限。新窗口拥有独立会话，`onEnter` 收到相同的指令 ID、全新的会话和调用 ID，`trigger` 为 `"window"`，不继承查询或输入。它可以继续创建窗口，关闭来源窗口不会关闭它。新窗口不能收回主界面，也不参与常规启动或快捷键的窗口复用。`single`、`multiple` 继续控制常规调用，`window.detach()` 仍用于分离当前页面。

保存自动分离偏好后，当前可见且可分离的 embedded 页面也保留状态迁移。启动预创建的 embedded 页面位于隐藏宿主窗口，首次打开时迁移到目标窗口并建立新的 invocation，不发送旧调用的 leave。尚未首次显示的页面不参加回收。插件行为在更多菜单的“运行设置”二级菜单中直接编辑，与设置页插件卡片共用偏好。插件 Esc 先交给页面弹层和 IME 消费，再按宿主视图栈处理：搜索是栈底，设置与嵌入插件按打开顺序入栈，ESC 逐级退回；由插件快捷动作直接唤起（搜索框可见或窗口隐藏）时没有来路，返回时以搜索为上一级。显式关闭（Header ×、执行后返回）直接回到搜索。主唤起键或失焦隐藏属于暂存，再次主唤起键恢复当前插件视图并把搜索补为来路，随后 ESC 回搜索；ESC、插件快捷键与分离窗口接管属于丢弃，视图立即复位为搜索。分离设置窗口聚焦时用插件快捷键打开嵌入插件，ESC 收起主窗口并回到分离设置。Esc 和标题栏返回共用 `pluginReturnSeconds`。-1 始终返回，0 始终隐藏，正数表示停留满相应秒数后再返回时隐藏。嵌入会话复用时宿主重新显示内容 WebView，避免白屏。settings 页（插件自己的设置页）保留 Esc 关闭自身，detached 最小化自身窗口，overlay 为 no-op：均不销毁会话、不取消分离。宿主 Header 与插件内容均处理 Esc；插件可调用 `sol.window.setEscapeEnabled(false)` 禁用当前会话的默认处理，关闭按钮仍有效，新会话默认启用。分离窗口的 Header 关闭按钮、系统标题栏关闭与窗口关闭请求只收起窗口并保留会话与分离状态，`window.close()` 与更多菜单的“结束运行”结束会话；取消分离只由显式 attach 触发。从启动器或插件管理运行插件时分离设置窗口先收起，快捷键直接切换分离窗口时设置页保持可见。宿主在唤起主窗口、显示/恢复分离窗口、显示设置窗口时执行前台激活并对未获得焦点的情况短暂重试，窗口获得原生焦点后各视图恢复输入框焦点。显式 complete 的自动返回只处理当前 embedded，程序调用与 fail 保留页面；宿主先返回搜索，再给予 IPC 响应宽限，销毁前复核 invocation 与窗口归属。隐藏后返回搜索的全局计时也覆盖 embedded 插件页面。

插件管理位于设置页，搜索、安装、导入、市场与配置复用同一栏目；更多菜单由设置页提供。已安装列表与详情卡片为存在已显示 ui 会话（含隐藏或最小化的分离窗口，不含预创建、插件设置页、图片置顶与脚本会话）的插件显示运行标识；“打开”按钮始终打开或恢复插件，点击运行标识弹出结束运行确认，确认后由 `plugins_stop` 关闭该插件全部会话并保留安装、配置与历史，录制/长图任务未结束时拒绝。运行状态通过宿主 `plugins:sessions` 事件实时更新。已安装列表按各插件指令使用记录的最新时间倒序（从未运行的按名称），可安装列表按市场 `publishedAt` 倒序、缺失时保持索引顺序。包与构建目录选择器绑定发起窗口，并在整个选择期间持有失焦隐藏保护。Header 无上下文标签时省略右侧分段，无子输入时保留弹性占位，使窗口控件靠右。内容布局一次提交完整矩形，避免迁移后的子 WebView 在分步位置与尺寸更新中重新读取旧父窗口坐标。

市场使用双列插件列表和同页详情；已安装插件可打开或跳到管理，详情展示实际版本、来源和已安装清单中的功能/输入匹配。窄窗口自动使用单列。索引继续采用最小规范，不展示没有数据来源的评分、下载量、作者或截图；安装与更新仍经过摘要、身份、版本、原来源和权限确认。

### 4.3 跨插件调用

`commands.open` 进入 ui 指令；`commands.call` 调用声明 argsSchema/resultSchema 的 script 或 ui 指令并等待结果。缺失 args 按 null 校验，传入 args 即创建新 invocation。调用方通过公开参数/结果交换数据，不读取目标插件的私有配置或凭据。ui 通过 `commands.complete(invocationId, result)` 提交 `ActionResult`，宿主校验其中 data 满足 resultSchema 后兑现调用方 Promise；校验失败拒绝本次提交，调用仍可纠正后完成。ui 业务失败通过 `commands.fail(invocationId, error)` 使调用方 Promise reject 为脱敏 SolError，不执行成功后的返回搜索策略；非程序调用时由宿主展示错误并保留页面。两个终结方法只允许所属 session 的当前 invocation；相同终结提交重试幂等，终结后不同结果或旧调用均返回 INVALID_CONTEXT。页面销毁、调用被替换或调用方取消/超时时，未完成的 call 以相应错误结束，不无限等待。

`open` 沿用目标 presentation，成功后目标脱离调用方生命周期。`call` 的 embedded ui 目标由宿主以独立窗口显示，已有页面保留 session、草稿与滚动并迁移；此程序调用呈现不受手动 detachable 开关限制，避免替换调用页面。call 完成或业务失败后保留目标页面并解除父调用关联；目标被新调用替换时仅结束旧等待。调用方关闭、替换、禁用或取消/超时会销毁尚未完成的关联目标，旧监视任务的清理须在会话锁内复核父 session/invocation/request，不能关闭新调用或已解除关联的页面。

程序调用不应用目标 script 的 afterSuccess、不隐藏调用页面、不计用户启动统计。只能调用清单 scopes.commands 声明且获准的目标；scope 使用精确且唯一的完整 commandId，不接受通配符，最多 256 项。检查目标启用、输入/结果 schema、资产转授和取消；图片与路径快照复制到目标配额并校验摘要，文件令牌复核来源会话后重新签发只读授权，输入最大 256 KiB。递归调用链禁止循环，含根调用最多 8 级；script 与 ui 可互相调用，但目标插件仍按自身类型运行。SDK timeoutMs 同时传给宿主，默认 30 秒，上限 120 秒，script 自身的执行期限仍生效。涉及在线数据发送时遵循已授权的服务与范围，服务地址变化重新授权。

### 4.4 原生任务

原生任务由 Rust 和插件 ID 持有，独立于 UI 页面、script 进程与 invocation。隐藏或重建页面、script 进程退出都不重复启动或结束任务；新页面读取任务快照后恢复订阅。插件禁用、更新、卸载或应用退出前先处理活动任务和待保存结果；保存失败保留结果并反馈，不能先切换插件或清除数据。录制槽位、格式与控制规则见本文 SDK 契约。

## 5. 开发与分发

插件工程包含清单、图标、配置 schema/defaults、模块化源码、构建配置和可运行指令。生成前校验目录，发生重名拒绝覆盖，失败仅清理本次创建的文件。

官方「开发者工具」插件（`com.sol.developer-tools`，能力 `developer:manage`）提供同一流程的图形入口：左右布局管理本地工程，新建时选择图标、名称、ID、类型（界面/脚本/混合）、语言（TypeScript/JavaScript）与模板（Vue/React/Preact/Svelte/Solid/原生），打开后可编辑工程信息、校验构建、打包并通过开发服务器实时预览。开发预览以显式注册进入插件系统，与正式安装一样出现在启动器，但图标叠加 DEV 徽标且不从市场更新；填写本机 HTTP 开发服务器地址时，界面入口直接加载该来源以保留 Vite HMR，脚本动作仍使用本地构建产物快照。开发注册不写入来源、不覆盖正式安装，停止预览只移除注册与宿主快照，不删除作者工程。

插件需要执行脚本时使用 SDK 的 `sol.process.exec`（宿主 `process.exec`）：在已授权项目目录内执行 shell 命令（Windows `cmd.exe`、其它平台 `/bin/sh`），输出上限 256 KiB、默认超时 120 秒。`sol.process.exec({ token, command, cwd?, timeoutMs?, confirmed? })` 是唯一的公开脚本执行 API（`token` 来自项目授权签发的目录令牌），返回 `{ stdout, stderr, code, durationMs, truncated, cwd, root }`；持有 `developer:manage` 授权的插件都可调用。宿主对递归删除、强制删除、`git reset --hard`、`git clean`、`git push --force`、格式化、`dd`、关机、下载后直接执行等危险命令做模式匹配：未带 `confirmed: true` 时返回 `CONFIRM_REQUIRED` 并说明原因，调用方应先让用户确认再带该标记重试。
需要按文件形态保存的较大数据（例如会话 transcript）使用 `storage.file*`，落在 `~/.sol/data/files/<plugin_id>/`，与包目录、KV 分离，便于直接查看、备份与迁移；文件不参与账号同步。

```text
plugins/script-example/
├─ sol.plugin.json
├─ public/icon.png            静态资源目录（Vite 约定），icon 相对包根解析
├─ src/commands/__tests__/
└─ dist/index.js              单文件、无外部 import 的 script 入口

plugins/ui-example/
├─ sol.plugin.json
├─ public/icon.png
├─ src/views/__tests__/
├─ dist/view.html
└─ dist/capture.html          overlay 或宿主约定专用页面入口
```

script 入口必须自包含：SDK 与业务代码打进同一文件，不能依赖 Node 内置模块、原生模块或运行期网络加载。`public/` 是 Vite 标准静态资源目录：开发服务器按根路径直出，构建时原样拷贝进 `dist/`，清单 `icon` 等包内资源一律放在这里。多个 `ui` 指令共享同一个 `entry` 页面（单 app 实例）：页面在 `onEnter` 里按 `ctx.commandCode` 用 `v-if` 切换视图组件，不要为每类指令另建 HTML 入口与 app 实例；`settingsEntry`、overlay 等宿主约定专用页面才使用独立入口。清单入口必须与构建后的实际路径一致。

市场索引提供插件 ID、版本、包地址与摘要，包放 releases/<id>/<version>.zip。来源可以是索引文件、本地/远程目录（读取目录内 `index.json`）或 Git 仓库（浅克隆到 `~/.sol/cache/git-market` 后读取 `index.json`），一个来源可包含多个插件。Git 来源可配置可选的仓库内相对路径 `path`，索引读取自 `<clone>/<path>/index.json`，包必须位于该子目录内；设置按 `url + reference + path` 组合判重，同一仓库不同子目录或分支可并存。宿主可同时配置多个来源，按插件 ID 聚合最高版本并保留全部提供来源；单个来源失败不影响其他来源。相对包地址按索引所在目录或索引 URL 解析。安装经过暂存、压缩路径/清单/schema/入口/摘要校验、授权、原子激活和注册，并把来源 ID 写入安装记录；已从某一来源安装的插件不从另一来源静默替换。用户配置与数据位于包目录之外。摘要保障内容完整性，不能独立证明发布者身份。

官方插件使用同一市场链路：构建期生成根索引 `plugins/index.json`，每个插件的包放在自身目录的 `releases/<version>.zip`（如 `plugins/sdk-demo/releases/0.1.0.zip`），打包时映射为应用资源中的 `official-market/`。官方市场打包保留已发布版本，根索引使用目录声明，刷新时自动读取目录内的各版本；同一插件的更新/切换必须来自原来源，版本选择采用顶部命令面板式弹窗（搜索 + 版本列表），标注最新/当前版本，选择当前版本即重新安装。旧版本包目录随安装保留，支持切换回旧版本；插件数据位于包目录之外，切换版本不删除用户数据。首次启动时宿主播种一个普通来源（ID `sol-official-market`，URL `sol://official-market`，运行时解析到应用资源目录）；它可编辑、启停、删除，删除后不会自动复活，重置全部设置后恢复默认来源。官方插件不默认安装，是否安装由用户在市场中决定，安装后与第三方插件一样可更新、卸载。

根索引只包含 `plugins` 与 `directories`。官方目录条目用 `version` 指定当前版本，只加载同名 ZIP 并核对包内版本。未指定版本的目录仍列出多个版本。显式条目必填 `id`、SemVer `version`、`url`、64 位十六进制 `sha256` 与 `engines`，`name`/`description` 可省略，支持本地化对象（如 `{ "zh-CN": "示例插件" }`）但不支持 `t:`（索引没有语言表，`t:` 只会显示去掉前缀的键名）；只有目录模式（读取 zip 内清单）同时支持本地化对象与 `t:`。显式条目与目录声明可带可选的 `publishedAt`（毫秒，上架/更新时间），宿主投影到市场条目用于“可安装”排序；缺失时保持市场索引顺序。一个索引最多包含 4096 个不同的插件版本；同一 ID/version 不能重复，未知字段或非法条目使该来源整次刷新失败。

```json
{
  "plugins": [
    {
      "id": "org.sol.example",
      "version": "0.1.0",
      "url": "releases/org.sol.example/0.1.0.zip",
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "name": { "zh-CN": "示例插件", "en-US": "Example Plugin" },
      "description": "可选说明",
      "engines": { "sol": "^0.1.0" }
    }
  ]
}
```

刷新市场时，宿主用条目或目录内 zip 清单的 `engines` 与当前 `HOST_SDK_VERSION` 比较；不兼容报价不生成 Offer。某插件全部报价都不兼容时不出现在市场列表，`SourceStatus.incompatible` 记录数量（可附 ID），UI 提示“N 个插件与当前 Sol SDK 不兼容”。安装预览解析清单后再次校验 `engines`，不能绕过市场门禁。

目录模式只声明插件 ID 与本地 releases 目录，版本由宿主扫描目录内的 zip 自动读取（读取清单、校验 ID/版本并计算摘要）：

```json
{
  "directories": [
    {
      "id": "org.sol.example",
      "path": "example/releases",
      "publishedAt": 1795348686731
    }
  ]
}
```

目录模式只允许本地索引；远程索引仍使用显式 `plugins` 条目。官方市场索引 `plugins/index.json` 只配置各插件的 releases 目录，版本增删只需保留/移除 zip；打包脚本为首次出现的插件写入 `publishedAt`（清单修改时间），后续打包保留既有值，避免每次构建刷新排序。

索引限制 4 MiB，压缩包限制 128 MiB；HTTP(S) 最多跟随五次无内嵌凭据的 HTTP(S) 重定向，读取限 30 秒，单来源刷新限 60 秒。远程索引不能引用本机文件，Git 来源的本地包只能位于仓库（或 `path` 指定的子目录）内；本地相对包路径拒绝越界与链接。刷新并行读取各源，停用来源不读取文件、不联网、不执行 Git。失败不修改已安装插件。

市场页支持来源新增、编辑、启停、移除和聚合搜索；编辑结束即时保存，失败或并发冲突保留草稿。版本选择保留全部来源，已安装插件默认选择原来源。安装预览显示来源地址、包摘要和能力授权；包清单 ID/version 必须与索引完全一致，预览及提交时再次核对来源快照。市场与本地安装之间也不允许跨来源替换；切换需先卸载。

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
│  ├─ window.ts               窗口状态、边界、Header 与固定
│  ├─ settings.ts             配置与凭据
│  ├─ storage.ts              插件 KV
│  ├─ developer.ts            插件开发工程管理与打包
│  ├─ icons.ts                实体图标
│  ├─ assets.ts               受控二进制与图像编辑
│  ├─ clipboard.ts            当前剪贴板、历史与回贴
│  ├─ files.ts                选择、读取、写入与路径定位
│  ├─ notification.ts         系统通知
│  ├─ network.ts              网卡与 IP
│  ├─ http.ts                 受控网络请求与 SSE 流式请求
│  ├─ process.ts              进程与端口
│  ├─ workspace.ts            编辑器最近工作区
│  ├─ system.ts               固定系统动作与外链打开
│  ├─ screen.ts               屏幕捕获、滚动长图与录屏
│  ├─ input.ts                输入监听与模拟
│  ├─ schedule.ts             定时任务
│  ├─ search.ts               主搜索框动态建议
│  ├─ ocr.ts                  本地识别
│  └─ log.ts                  结构化日志
├─ core/                      桥、传输、错误与调用封装
│  ├─ bridge.ts               请求、取消、订阅与 webview/script 传输
│  ├─ transport.ts            运行环境探测
│  ├─ errors.ts               错误码与 SolError 重建
│  └─ call.ts                 通用调用、事件与 ui 上下文检查
└─ utils/                     无状态工具
   └─ base64.ts               二进制过桥编码
```

每个 api 文件同时维护实现与公共类型，不为单项能力建目录；跨模块 DTO 由 `@sol/core` 唯一定义，SDK 重导出供作者使用。api 只依赖 core 与契约，不通过根入口互相循环导入。测试放在 `src/__tests__` 并按能力分文件。script/ui 选择对应传输，公共入口不访问 DOM 或初始化 Tauri，UI 专属方法在调用时检查上下文。

能力组织参考 [uTools API](https://www.u-tools.cn/docs/api-reference/events.html) 的生命周期、窗口、输入、复制、存储和系统能力分组；Sol 使用受控服务桥提供对应能力，不向插件暴露 Node 或任意原生模块。

### 6.2 调用与传输

```ts
import { sol } from "@sol/sdk";
import type { InvocationContext } from "@sol/sdk";
```

除监听注册与 log 外，能力调用返回 Promise。失败 reject 为 `SolError`，不返回含糊的布尔成功状态；业务预期的部分失败用专用返回类型表达，例如 TerminateResult 和 PasteResult。

`ui` 通过 Tauri `plugin_bridge` 调用；`script` 通过宿主注入的脚本桥写入 stdin/stdout JSON Lines 帧，由宿主代理同一组方法。两种传输都使用 `{requestId, invocationId, method, params}` 与 `{requestId, ok, result|error}` 结构，所有 params/results 在边界校验。script 的插件 ID、session 与 invocation 由宿主从进程句柄绑定，请求中的标识只用于路由，不构成凭据。

`CallOptions` 接收 invocationId、本地 `AbortSignal` 和 timeoutMs。SDK 为请求分配 requestId，信号通过取消消息通知宿主，不序列化 AbortSignal；宿主针对可取消 I/O 与查询停止工作。取消不会撤销已提交的系统操作。常规请求由宿主设定有限超时，记录停止、视频封装等操作有各自超时预算；插件的 timeoutMs 不能绕过宿主上限。script 环境提供最小 `AbortController`/`setTimeout` 兼容层，长同步计算由宿主超时终止进程。

新的业务调用必须传入捕获的 ctx.invocationId，包括 files、developer、notification.show、commands.open/call、HTTP、IP、剪贴板写入/回贴、进程结束、system.run、screen.createSelection/capture/scroll.start/record.start、OCR；宿主拒绝已替换的调用。signal 用于取消但不能代替身份关联，旧异步回调不能从全局当前上下文借用新 ID。配置/主题/UI/窗口/资产读取等是会话自有操作；已存在录制或长图任务的 get/control/subscribe 按 pluginId 与当前 session 授权，不绑定创建任务时的旧 invocation，因此同一插件可在新会话中继续操作任务。设置会话的授权 HTTP 测试可没有 invocationId，其余业务入口缺失返回 INVALID_CONTEXT。

宿主以 `{requestId, ok, result}` 或 `{requestId, ok:false, error:{code,message,details}}` 响应。SDK 将脱敏错误重建为 Error 对象，不只依赖编译期类型。

大图像、文件和视频用资产 ID 与受控二进制协议。`Uint8Array` 方法采用二进制上传/响应，不能把字节数组逐元素转为 JSON；ui 浏览器展示用 `assets.getUrl`，返回链接只在所属会话授权下有效，script 不能使用该 URL 方法。录屏原始帧不通过 JS IPC。

受控资产 URL 支持 GET/HEAD 和单个 bytes 范围（固定起止、开放结束、后缀）。有效范围返回 206 与 Content-Range，无效/越界/多范围返回 416；HEAD 不返回内容，未知 If-Range 验证器回退完整资源。每次请求仍检查所属会话、插件启用状态与 URL 租约，不能用范围请求绕过授权或已回收链接；响应保持 no-store。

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

宿主返回 CaptureSource.scaleFactor，UI 将 CSS 选区转换成物理像素后交宿主校验。未指定 coordinateSpace 时使用桌面物理坐标，允许负原点；coordinateSpace 为 source 时使用来源内的物理像素，原点为 (0,0)。跨屏 DPI 不允许假定统一缩放；源窗口移动/关闭时选择句柄失效，重新选择。裁剪后再标注：ImageEdit 内所有标注和打码坐标相对裁剪后的图像，越界拒绝。

### 6.4 宿主信息、生命周期与命令

| API                      | 参数与返回                                                            | 上下文与错误                                                                                                                           |
| ------------------------ | --------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| host.getInfo             | HostInfo：平台、locale、主题、presentation、sdkVersion 与 hostVersion | 所有会话；presentation 为 embedded/detached/overlay/script/settings；不返回机器标识；sdkVersion 对应 `engines.sol`，hostVersion 仅诊断 |
| host.getCapabilities     | feature 名数组 → 每项 supported/authorized/osPermission/reason        | 不主动弹系统授权；支持与授权分别判断                                                                                                   |
| host.requestOsPermission | feature → 授权状态                                                    | 只能申请已获插件授权的系统功能；用户操作触发，不反复自动弹窗                                                                           |
| host.onThemeChange       | 回调 ThemeSnapshot                                                    | ui 会话；script 在调用开始时读取 getInfo，不提供跨调用主题订阅                                                                         |
| host.onLocaleChange      | 回调 locale 字符串 → Unsubscribe                                      | 仅 ui 会话；语言切换时收到新 locale；script 每次调用读取 getInfo().locale                                                              |
| commands.register        | handler 名、ActionHandler → Unsubscribe                               | script；只允许清单声明的 handler，同名重复注册报错                                                                                     |
| commands.ready           | 无参数 → void                                                         | script 注册后、ui 生命周期注册后显式握手；重复 ready 幂等，缺 handler 返回 INVALID_CONTEXT                                             |
| commands.open            | commandId、CommandCall → invocation/session/reused                    | 两种指令均可；目标必须为 ui 指令，验证 commands:call 及目标 scope                                                                      |
| commands.call            | commandId、CommandCall → ActionResult                                 | 两种指令均可；目标需声明 argsSchema/resultSchema；等待结果，程序调用不应用目标隐藏策略                                                 |
| commands.complete        | invocationId、可选 ActionResult → void                                | 仅 ui 页面；script 以 handler 返回表示完成；幂等，不重复 usage；旧调用返回 INVALID_CONTEXT                                             |
| commands.fail            | invocationId、SolError → void                                         | 仅 ui 页面；报告业务失败并终结调用，不应用成功策略；身份与幂等规则同 complete                                                          |
| lifecycle.onEnter        | 回调 InvocationContext                                                | 仅 ui；首次/复用页面接收输入；新 invocation 取消旧 signal                                                                              |
| lifecycle.onShow         | 无参数 → Unsubscribe                                                  | 仅 ui；页面显示时通知，重复可见状态不重复触发；无新输入的页面恢复通过此事件处理                                                        |
| lifecycle.onHide         | 无参数 → Unsubscribe                                                  | 仅 ui；页面隐藏时通知，重复隐藏状态不重复触发；不结束当前 invocation 或原生任务                                                        |
| lifecycle.onDetached     | 无参数 → Unsubscribe                                                  | 仅 ui；页面成功分离时通知；失败不触发，重复 detached 状态不重复触发                                                                    |
| lifecycle.onAttached     | 无参数 → Unsubscribe                                                  | 仅 ui；分离页面重新嵌入时通知；settings/overlay 不视为 attached，失败不触发                                                            |
| lifecycle.onLeave        | replaced/returned/closed/disabled                                     | 仅 ui；清理当前 invocation 工作                                                                                                        |
| lifecycle.onDispose      | 无参数                                                                | 仅 ui；清理整个 session；崩溃不能保证送达                                                                                              |

host.requestOsPermission 与能力查询共用状态返回，但先复核当前调用及底层插件授权；录制子能力使用 screen:record，滚动子能力使用 screen:capture，自动回贴还须 clipboard:history。设置页允许显式申请，预创建或已结束的业务调用拒绝。macOS 使用系统屏幕、麦克风、事件投递和输入监听的权限接口；每种提示在本次宿主运行中只申请一次，用户拒绝后不循环弹窗。Windows 麦克风被系统拒绝时打开固定的隐私设置页，打开设置不表示已获授权。Linux 的权限状态由现有桌面服务决定；Wayland 屏幕共享未提供共享来源选择，独立权限申请返回明确的不支持原因。申请结束后重新探测，返回一项 CapabilityStatus，不采纳插件声称的授权状态。

feature 是本章权限表中的能力名称；screen:capture 与 screen:record 另提供 `screen:scroll-auto`、`screen:scroll-manual`、`record:mp4`、`record:gif`、`record:system-audio`、`record:microphone`、`record:pause`、`record:trim` 子能力状态。视频裁剪目前仅支持 Windows。`system:window` 提供前台窗口和资源管理器目录，`system:browser-url` 单独标识浏览器地址读取能力，当前三端均未实现。子能力仍需要父能力授权。

Windows 媒体能力在后台执行所请求的实际样本探测：WGC 读取 2×2 短帧，H.264/AAC 和 GIF 编码宿主生成的颜色/音频样本后再解码，系统音和麦克风从默认设备取得带 QPC 的采集包。系统音探测采用无声播放，不播放测试音；麦克风探测最多等待 500 ms。屏幕与音源样本只在原生内存检查，不传给插件，不创建录制任务或持久资产。未授权插件可以查询支持状态，但仍不能调用录制或捕获；系统拒绝时保留 supported 与 osPermission=denied 的区分并返回原因，不弹系统授权。macOS 探测代码使用 ScreenCaptureKit 帧、H.264/AAC/GIF 编解码与带 host clock 的音源样本；麦克风权限未确定时只报告原因，不申请权限。Linux 按已接入的 X11/Wayland 捕获、长图、MP4/GIF 编解码和音源样本探测结果报告，桌面协议或运行库不支持的能力返回具体原因。两平台已通过完整应用与测试目标检查、系统库链接，原生实测状态单独记录。

script handler 收到 InvocationContext，成功返回 void 或 `{data: JsonValue}`。公开可调用指令的 data 必须满足 resultSchema；失败可抛 SolError，普通错误由宿主脱敏为可展示错误，不把堆栈路径、key 或请求头暴露到调用方。handler 返回后进程结束，未 await 的异步工作不保证完成。

### 6.5 UI 与窗口

| API                        | 参数与返回                                 | 约束                                                                                                                                                                                                                                                                                                                         |
| -------------------------- | ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ui.setSubInput             | SubInputOptions 或 null → void             | 仅 ui 的 embedded/detached/settings；overlay 与 script 返回 INVALID_CONTEXT。`header: "none"` 时没有宿主 Header，值被保存但不渲染输入框，按键路由按无 subinput 处理。`focus: true` 请求内容区焦点，`focusHeader: true` 聚焦宿主 Header 搜索框；进入视图/窗口重新显示时，只要最近一次请求不是 `focus: true` 就聚焦 Header     |
| ui.onSubInput              | change/submit/navigate 与完整 value        | 仅 ui；change 只在 IME 组合完成后通知，Enter 选词不触发 submit。navigate 的 direction 为 up/down/left/right；焦点在 Header 按钮/标题/空白区等非输入区域时，宿主窗口级路由方向键为 navigate、可打印字符与 Backspace 为聚焦并修改 subinput；输入框内左右键在文本中部仍移动光标，光标到边界才导航                               |
| ui.onHeaderKey             | HeaderKeyEvent → Unsubscribe               | 仅 ui；Header subinput 聚焦时转发普通 keydown（按键、修饰键、输入值与选区），不替代 onSubInput。宿主默认动作启用时 ESC 与 Ctrl/Cmd+D 改走 onDefaultAction；此通知不能取消宿主行为                                                                                                                                            |
| ui.onDefaultAction         | DefaultActionEvent → Unsubscribe           | 仅 ui；Header 与内容区在执行宿主默认动作前共用的同步事件。action 为 escape 或 toggleDetached，source 为 header 或 content；preventDefault() 只取消本次动作，defaultPrevented 在监听器间共享；必须在 await 前取消                                                                                                             |
| ui.toast                   | message、tone → void                       | script 与 ui 均可用；由宿主在调用所在场景反馈，文本不渲染为 HTML                                                                                                                                                                                                                                                             |
| ui.confirm                 | title/message/button labels → boolean      | script 与 ui 均可用；宿主确认弹层，不可用来绕过插件权限授权                                                                                                                                                                                                                                                                  |
| ui.setWindowSize           | { width?, height?, contentHeight? } → void | 仅 ui；`height` 直接指定窗口总高度（高 240–900）；推荐结果列表类插件传 `contentHeight` 上报内容区实测高度，由宿主按会话 Header/边框换算窗口总高度（高 120–900），插件无需反推 chrome。省略的边保持当前值，宽限制 420–1400。声明值作为会话级权威尺寸并广播 `plugin:window-size`，宿主初始布局以其为准，不会被清单默认尺寸覆盖 |
| window.getState            | → PluginWindowState                        | ui；返回 presentation、header、chrome、title、可见/焦点/最小化/最大化/全屏、固定、可缩放、Esc、bounds、scaleFactor 与 insets                                                                                                                                                                                                 |
| window.onStateChange       | 回调 PluginWindowState                     | ui；窗口移动、缩放、焦点、最小化/最大化、全屏和 Header 变化时通知                                                                                                                                                                                                                                                            |
| window.hide/show/close     | 无参数 → void                              | 仅 ui；overlay 只能请求关闭自身；活动录制关闭走保护流程                                                                                                                                                                                                                                                                      |
| window.create              | { args? }? → void                          | 当前 UI 指令新建独立窗口，参数按该指令的 argsSchema 校验。仅 embedded、detached 可用。                                                                                                                                                                                                                                       |
| window.detach              | 无参数 → void                              | 仅 ui 的可分离 embedded；迁移保留 session，失败仍保留原面板                                                                                                                                                                                                                                                                  |
| window.minimize            | 无参数 → void                              | 仅 detached；最小化不销毁会话                                                                                                                                                                                                                                                                                                |
| window.maximize/unmaximize | 无参数 → void                              | 仅 detached                                                                                                                                                                                                                                                                                                                  |
| window.setFullscreen       | boolean → void                             | 仅 detached；进入或退出系统全屏                                                                                                                                                                                                                                                                                              |
| window.setBounds           | Rect → void                                | 仅 detached；逻辑像素，宿主校验范围和最小尺寸                                                                                                                                                                                                                                                                                |
| window.setResizable        | boolean → void                             | 仅 detached                                                                                                                                                                                                                                                                                                                  |
| window.setAlwaysOnTop      | boolean → void                             | 仅 detached；切换固定/取消固定，并同步 Header 状态                                                                                                                                                                                                                                                                           |
| window.startDragging       | 无参数 → void                              | detached/overlay；必须在鼠标按下期间调用                                                                                                                                                                                                                                                                                     |
| window.setTitle            | string → void                              | 仅 detached；更新原生标题和宿主 Header 标题                                                                                                                                                                                                                                                                                  |
| window.setHeader           | `{ visible, title? }` → void               | 仅 detached；运行时显示/隐藏宿主 Header，并重排内容区                                                                                                                                                                                                                                                                        |
| window.setEscapeEnabled    | boolean → void                             | 仅 ui；当前会话默认启用，false 禁用整个会话的宿主默认 Esc 及对应默认动作事件。单次取消用 ui.onDefaultAction；embedded 按来路返回或隐藏，detached 最小化，overlay 不关闭自身，插件设置页关闭；关闭按钮不受影响                                                                                                                |

宿主负责 embedded 的胶囊/搜索/更多、detached 的图标/标题/搜索/固定/更多/窗口控制，以及 overlay 的窗口边界、焦点、Esc、超时和销毁。`chrome: "system"` 时窗口按钮由系统提供，宿主 Header 只保留插件图标、标题、搜索和固定等应用级控件。SDK 不提供随意创建透明窗口或给任意窗口注入 HTML 的接口。`header: "none"` 时插件自绘 Header，必须保留可拖动区域和关闭路径。预览视频/GIF 使用 assets.getUrl 配合 HTML video/img，仅 ui 可用。

插件可按页面当前状态取消某一次默认动作，无需来回切换会话级 Esc 开关：

```ts
const unsubscribe = sol.ui.onDefaultAction((event) => {
  if (event.action === "escape" && popupOpen.value) {
    event.preventDefault();
    popupOpen.value = false;
  }
});
// 页面清理时调用 unsubscribe()。
```

所有监听器共享同一次事件；取消不阻止后续监听器收到通知。回调结束后立即执行未取消的默认动作，异步取消不能撤回已执行的动作；未注册监听器时直接执行默认行为，不在 SDK 初始化后重放。菜单、对话框、IME 和重复按键继续按优先级处理。ESC 的普通 DOM / Header 旧关闭回调仍被隔离，自定义返回逻辑应放在 onDefaultAction 中；该事件不拦截插件显式调用的 window.close/hide/detach 或标题栏按钮。

**Header 身份跟随打开的指令**：会话信息 `PluginSessionInfo` 的 `name`、`iconUrl` 与 `title` 以命中的 `CommandInfo` 为准，而不是固定取插件清单。静态指令使用本地化后的指令名，动态模板指令使用配置项的 `name`；指令图标（`CommandInfo.iconUrl`，含 `iconFrom: "url"` 推导的站点 favicon）优先于插件默认图标，未声明图标时回退插件图标。仅在清单 `window.title` 显式声明时才覆盖 Header 标题；设置页等没有命中指令的会话仍显示插件名。分离窗口的原生图标同样尝试解码指令的本地 data URL，远程 favicon 与 SVG 无法同步解码时回退插件图标。

**窗口尺寸的会话级权威值**：`ui.setWindowSize` 除立即调整窗口外，还把尺寸写入 `Session.windowSize` 并向所属窗口广播 `plugin:window-size`。`sessions::info()` 的 `width` / `height` 优先返回该值，宿主外壳在 `onMounted` 的初始布局读取它，尺寸变化事件也会让外壳重新应用并补一次 `syncBounds`（重报子 WebView 边界），因此插件的动态高度不会被 `window` 配置里的固定默认值覆盖，窗口变高后内容区也不会留白。

**内容高度驱动的窗口尺寸（推荐）**：结果列表类插件应传 `contentHeight`，宿主按会话的 `header` / `chrome` / `presentation` 精确计算窗口总高度（普通 host chrome 为 Header 56 + inset 2，隐藏 Header 或 overlay 只计 inset），并限制在 120–900 逻辑像素。插件只需用 `ResizeObserver` 测量列表容器的自然高度后上报，不要用「`bounds.height - window.innerHeight` 反推 Header + 行数 × 假设行高」：原生窗口改尺寸与子 WebView 边界同步是异步的，两者不同步时反推值会漂移，导致底部留白或高度卡死。上报应做收敛判断——内容高度未变且插件视口已贴合内容时跳过；内容变化（如搜索结果变少）或窗口被外部改回默认尺寸导致视口偏离时重新上报，即可自愈。旧宿主不认识 `contentHeight` 时插件应捕获错误回退到 `height`。

### 6.6 配置、凭据与 KV

macOS 凭据使用本机 Keychain，Linux 使用加密 D-Bus Secret Service 会话；存在性与清理只查询元数据。缺少或拒绝系统服务时报错，不使用明文文件代替。两种适配器已经接入配置引用、孤儿恢复和卸载服务，完整应用与测试目标已通过编译和系统库链接，原生验收仍待完成。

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
| storage.fileRead      | key → string 或 null                   | 插件私有文件区；相对 key，单文件读取上限 8 MiB              |
| storage.fileWrite     | key/text → void                        | 临时文件 + rename 原子写入；拒绝符号链接与越界 key          |
| storage.fileRemove    | key → void                             | 幂等删除单个文件                                            |
| storage.fileList      | 可选 prefix → string[]                 | 递归列出私有文件区，最多 2000 项                            |

插件配置入口位于已安装插件页面与插件 Header 的“插件设置”按钮；插件行为快捷开关位于插件的管理页，两者编辑同一份宿主偏好。默认使用宿主渲染的 schema 表单；插件可用 settingsEntry 打开独立设置 session，不执行命令或计 usage。字段 field 是 schema 明确声明的稳定 ID，可含多引擎命名空间；不允许临时新增未声明的 key 名绕过权限。同步载荷按插件整体传输配置、按键传输 KV；单键 64KB、单插件 KV 总量 1MB，凭据不参与同步，插件应使用 secret API 而非 KV 保存密钥。需要按文件形态保存的较大数据（例如会话 transcript）使用 `storage.file*`，落在 `~/.sol/data/files/<plugin_id>/`，与包目录、KV 分离，便于直接查看、备份与迁移；文件不参与账号同步。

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

`icons.resolve` 的 size 为 1–128 的整数 CSS 像素，按调用会话窗口的实际缩放向上取整，物理尺寸最多 1024 像素；返回保持宽高比的 PNG 资产。路径来源必须持有本会话的有效 pathToken，图片仅解码有效 PNG/JPEG/WebP；file-type 来源只接受 1–256 字符的文件名或扩展名（不含路径分隔符与控制字符），按系统关联解析图标且不读取目标文件；process 来源还要求 process:list 并在读取前后复核出生标识。pluginId 只能定位已安装插件清单声明的图标，不接受插件内部路径。静态 SVG 使用本地渲染器，不加载外部资源。同一会话仍持有的同内容资产复用并增加一次 retain，调用方须为每次成功 resolve 平衡 release；其他会话取得自己的授权资产。

Windows 文件、快捷方式、AppsFolder 与默认浏览器共用宿主 Shell 提取器和内容缓存，读取实际位图尺寸并转换预乘 alpha。系统 text/file/folder 使用实际关联或系统资源；系统未注册剪贴板对象图标时返回 UNSUPPORTED_FEATURE。macOS/Linux 的进程图标已接入出生标识复核与原生文件图标提取。macOS 默认浏览器通过 Launch Services 查询关联应用，系统 text/file/folder 从 NSWorkspace 取得原生类型图标，clipboard 使用系统 SF Symbol；旧系统或未提供符号时明确失败，不用静态图片代替。生成 PNG 前复制 NSImage，避免改变系统复用实例，输入/输出均限 16 MiB；独立 macOS 目标编译通过，实际像素、缩放和外观仍待实测。Linux 使用 GIO 查询 HTTPS 关联和文件类型图标，GTK Icon Theme 提供实际主题图标；应用清单的 Icon 可为主题名称或实体图片。后台只传名称和路径，GTK 对象与 PNG 编码留在主线程，输出限 16 MiB，缺失来源明确失败。Linux 图标接口已通过完整应用与测试目标检查及 GTK 系统库链接，桌面像素仍待验收。

export format 与资产类型必须兼容。图片转码可由资产服务完成；录制 MP4/GIF 格式在 record.start 选择，export 不承担视频跨格式转码。置顶、预览、历史项和正在运行的任务持有资产，清理不能删除这些内容。

### 6.8 剪贴板与历史

| API                        | 参数与返回                   | 权限与语义                                                                                                             |
| -------------------------- | ---------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| clipboard.read             | → ClipboardContent 或 null   | clipboard:read；读取当前内容，不隐式创建历史项                                                                         |
| clipboard.write            | 完整 ClipboardContent → void | clipboard:write；所有平台可支持格式经适配器恢复，不支持格式明确反馈                                                    |
| clipboard.writeText        | text → void                  | 纯文本写入；不会自动回贴                                                                                               |
| clipboard.writeImage       | assetId → void               | 解码合法图像并恢复平台图片格式                                                                                         |
| clipboard.writePaths       | PathItem[] → void            | 保留文件/目录对象及混合项；快照文件映射到快照路径，不写成文本                                                          |
| clipboard.onChange         | 无内容通知                   | clipboard:read；收到后显式 read，宿主抑制自写循环                                                                      |
| clipboard.paste            | 历史 itemId → PasteResult    | clipboard:paste + clipboard:history；恢复原格式、隐藏/处理窗口、恢复最近非 Sol 目标并系统粘贴；`pasted` 是唯一成功标志 |
| clipboard.pasteText        | text → PasteResult           | clipboard:paste；写入文本后按同一回贴流程粘贴，内容不进入历史；失败时保留剪贴板内容并提示手动粘贴                      |
| clipboard.pasteImage       | assetId → PasteResult        | clipboard:paste；写入 PNG/JPEG/WebP 后回贴，内容不进入历史                                                             |
| clipboard.history.list     | HistoryQuery → HistoryPage   | clipboard:history；limit 受限，opaque cursor，文本/类型/固定筛选                                                       |
| clipboard.history.get      | itemId → item 或 null        | 获准历史；null 表示已经删除，不返回失效资产权限                                                                        |
| clipboard.history.remove   | itemIds → void               | 事务删除，资产在无人持有后清理；固定项显式删除可删除                                                                   |
| clipboard.history.pin      | itemId/pinned → void         | 更新固定状态，固定项不被常规保留期清理                                                                                 |
| clipboard.history.onChange | 无内容通知                   | 新采集、快照完成、删除、固定或过期触发，页面重读分页                                                                   |

文件内容在历史采集时复制到宿主快照资产，目录保存路径引用。snapshotState 和每项 availability 区分保存中/失败/部分成功；snapshotError 与每项 error 返回脱敏失败原因；保存中不能回贴未完成副本，用户可以查看失败原因；整条存在未完成/失效项时 paste 拒绝回贴并返回 pasted=false、clipboardRestored=false，不隐式丢弃部分文件。不能静默把失败快照冒充 ready。文件快照持久化后原文件删除仍能回贴；目录不存在时 PasteResult.reason 明确提示 TARGET_UNAVAILABLE，并且不部分回贴；调用标识/权限无效仍 reject SolError。

历史只由后台监听采集，启动建立基线，read 不隐式新增记录；宿主自写与回贴按剪贴板序号抑制采集，相邻复制按内容及来源标识去重。查询默认 50 项、最多 100 项，每页持久载荷预算 8 MiB（单个大项仍完整返回），游标绑定查询条件。文件或图像写入/回贴同时最多两项；图片最多 32M 像素，文本/HTML/RTF 合计最多 4 MiB。单个图片文件按图片记录保存并回贴图像数据，微信等只提供临时文件路径的应用不再依赖可能已删除的源文件；非图片单文件、目录与多文件仍作为文件对象保留原名和字节；系统同时提供文件、图像、文本和富格式时保留全部语义格式。Windows 批量写入一次打开剪贴板并检查每项格式提交，图像提供 PNG 和 DIBV5，文件提供原生文件对象；不使用会忽略单项错误或清空前序格式的库批量写入。

macOS 回贴记录实际前台进程的出生标识与辅助功能窗口引用，恢复前后重新核对原窗口；没有辅助功能权限、原窗口关闭或焦点恢复失败时保留原格式并提示手动粘贴。发送前等待 Command/Shift/Ctrl/Option 松开（1000 ms，恢复前台后再等 500 ms），禁止在组合键仍按下时注入。`CGEvent::post_to_pid` 返回 `void`，宿主无法观察单条事件是否失败，因此**不实现**设计稿中的“key-up 后整体重试”：只在发送前的辅助功能权限门禁失败时等待 20 ms 复核一次，仍失败才返回错误；权限通过后四个预构建事件只发送一次。Linux X11 记录 DISPLAY、根窗口、原窗口 ID 与进程出生标识，用窗口管理器协议请求恢复焦点，再查询实际键盘映射并经 XTEST 发送 Ctrl+V；发送失败时先补发 V/Ctrl key-up 释放残留按键，20 ms 后在 `grab_server` 内复核目标并整体重试一次；最终复核和按键期间短暂阻止其他客户端的焦点/映射请求，任何退出路径释放服务器。两平台的回贴支持与系统权限分别查询，不弹出权限申请、不发送探测按键。Wayland 原生窗口回贴尚未接入；macOS/Linux 目标检查只验证实现与接口，原格式恢复和实际目标回贴仍待对应桌面验收。

macOS 原格式恢复使用宿主批量写入器。文本、HTML、RTF、PNG 与每个文件 URL 都先准备到 NSPasteboardItem；全部文件必须存在且为绝对路径，NSURL 负责路径编码。首个文件与其他表示共用首个 item，其余文件各用一个 item，最后一次提交全部对象。格式准备、图片编码或任意文件失败时不清空旧剪贴板；系统提交失败明确反馈，不承诺清空后的回滚。Linux X11 复用一个宿主剪贴板上下文，串行读取和写入，避免每次历史采集或回贴都创建上游常驻服务线程；连接失效仍明确返回错误。

Linux X11 的剪贴板序号来自 XFixes 2 所有权事件，查询不递增；连接重建使旧快照失效。连续变化时一次采集最多重试三次，无法验证版本时不发布快照。Wayland 使用独立的 ext-data-control / wlr-data-control 后端，绑定一个 seat；同一快照的格式来自同一 offer，格式相同的图片替换也改变序号。文本、HTML、RTF、图片和本机 file URI 可读写，远程 URI 不成为文件授权。读写和协议等待有期限，大小与图片解码有限额；超时读取者只丢弃本次传输。未提供 data-control 的桌面明确返回不支持，不将 XWayland 的局部剪贴板冒充整个 Wayland 会话。host.getCapabilities 的剪贴板状态来自后端探测，插件授权仍独立判断；真实桌面互操作仍待 Linux 验收。

剪贴板写入已完成但系统粘贴因焦点/权限失败时，PasteResult 为 pasted=false、clipboardRestored=true；这只是“可手动粘贴”的部分结果，不是成功。插件必须以 `pasted` 作为唯一成功标志：失败时保留结果并通知用户，不能仅凭 `clipboardRestored` 隐藏窗口或提示成功；固定窗口无论成功失败都不主动隐藏。该结果不表示目标应用一定接受了格式，真实系统验收检查目标实际内容。图片历史条目可通过插件菜单“保存图片…”导出为普通文件（需 assets:export 权限）；复制的图片与系统截图都会持久保存为历史资产。唤起前前台目标由宿主捕获，不由插件伪造窗口句柄；粘贴时优先读取收起宿主窗口后的即时前台窗口，其次使用后台跟踪到的最近非 Sol 前台窗口，最后回退会话快照；已失效（应用已关闭、无同进程可见窗口）的目标会被跳过，`show()` 会用当前跟踪结果刷新快照。剪贴板监听线程低频跟踪最近的非 Sol 前台窗口，菜单、工具提示、输入法候选以及任务栏、开始菜单、桌面与通知等系统外壳不作为目标；记录的窗口句柄失效时回退到目标进程当前最大的可见顶层窗口并记录日志，找不到才返回 TARGET_UNAVAILABLE。目标应用隐藏到托盘或关闭时无法自动粘贴，宿主仍会恢复剪贴板内容。

回贴的窗口与按键处理三平台一致：embedded/main 与非固定分离窗口先隐藏，分离窗口同步 `session.visible=false`，再恢复目标前台；固定在顶部的分离窗口保持可见，只临时取消置顶，粘贴结束（含失败）恢复置顶，不改变会话可见性。发送按键前等待 Ctrl/Shift/Alt/Win（macOS 为 Command）松开，超时才返回 TARGET_UNAVAILABLE 并提示松开修饰键。Windows 在 `SendInput` 部分成功时先补发 key-up，20 ms 后重试一次；X11 在 XTEST 失败时释放残留按键后重试一次；macOS 按上一段所述的权限门禁重试边界执行。三点均失败时返回明确错误，不伪造成功。

剪贴板历史同步是宿主能力，默认关闭；插件不能主动触发上传或指定远端范围。同步来的文本与图片条目与本地条目使用同一历史 API，但文件/目录项、快照与录屏不进入普通同步；远端图片按需下载，未下载时只读元数据且正文不可用。删除以 tombstone 传播，插件观察到删除后不能重新上传。

### 6.9 网络与进程

| API                | 参数与返回                                    | 权限与约束                                                                                                              |
| ------------------ | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| network.interfaces | → NetworkInterface[]                          | network:interfaces；名称、状态、地址族与作用域                                                                          |
| network.getLocalIp | LocalIpOptions → string                       | 同权限；优先选指定有效网卡，否则非回环有效 IPv4/IPv6，空结果 NOT_FOUND                                                  |
| http.request       | HttpRequest → HttpResponse                    | http 与 origin/path scope；每次重定向复查，限制响应大小和超时                                                           |
| http.stream        | HttpRequest & { stream: true } → HttpResponse | 同 http；仅页面会话，2xx `text/event-stream` 走增量，事件经 `http-stream`，最终以完整 body 对账                         |
| http.getStatus     | → HttpAuthStatus                              | http；返回当前解析出的 origin/path 范围与授权状态                                                                       |
| http.authorize     | → HttpAuthStatus                              | http；仅页面会话；弹系统确认框后按当前范围更新授权，settings 会话无需 invocationId                                      |
| process.list       | ProcessQuery → ProcessEntry[]                 | process:list；名称模糊、数字端口过滤；返回工作集内存（无权限时缺省）；端口不可读取时 portsAvailable=false，不伪装空端口 |
| process.terminate  | ProcessRef、graceful/force → TerminateResult  | process:terminate；结束前复核出生标识，结束后验证退出；系统拒绝提供手动命令                                             |
| process.exec       | token、command、cwd?、timeoutMs? → 执行结果   | developer:manage；令牌限定项目根与 cwd，输出截断 256 KiB、超时 1–600 秒                                                 |
| system.run         | lock/sleep/empty-recycle-bin → void           | system:lock / system:sleep / system:empty-recycle-bin；仅声明的固定动作，回收站清空由宿主确认，无任意 shell             |
| system.openUrl     | http/https 链接 → void                        | system:open-url；由宿主校验协议后用默认浏览器打开，不接受文件或自定义协议                                               |

HTTP 非 2xx 返回 HttpResponse.status，由引擎适配器映射 PROVIDER_ERROR/QUOTA_EXCEEDED；网络断开、超时、JSON 解码错误分别明确，不吞错误当空结果。请求默认不自动重试有副作用方法。auth 从本插件声明凭据注入 header/query/form，凭据只发获准 origin；重定向跨 origin 禁止转发认证。插件自己的普通 headers/body 不得包含从 SDK 获得的明文 key 写进日志。解析 originSetting 时未配置的空地址不参与范围与授权；插件设置页保存 BaseURL 后应重新调用 http.getStatus，未授权时提供 http.authorize 入口，修改 origin 仍须用户确认。宿主返回的响应体不包含本次注入的凭据原文。

非流式 HTTP 宿主总预算为 30 秒，包含插件状态锁等待，等待期间继续复核调用与取消（流式请求改用上文的 `timeoutMs`/`idleTimeoutMs`）；最多跟随 5 次重定向；默认响应限 1 MiB，调用方可指定最多 4 MiB，按实际读取字节检查。跨 origin 后不重新注入凭据，移除认证请求头、Cookie、认证查询项和表单认证字段；保留其他普通正文。303 及 POST 的 301/302 转为 GET，307/308 保留方法和普通正文。取消、会话结束与 invocation 替换会停止连接；插件页面的 CSP 仍禁止直接连接外部地址。

**流式：`http.stream` 已实现。** `HttpRequest` 增加 `stream`、`idleTimeoutMs`（1000–60000 毫秒，默认 30000）与 `timeoutMs`（1000–300000 毫秒，默认 120000）；`stream: true` 时 `responseType` 固定按 `text` 处理，非流式路径不变。SDK 以 `request.timeoutMs ?? options.timeoutMs ?? 120000` 夹在 1000–300000 内作为有效总期限，并把它随桥请求转发给宿主。`sol.http.stream(request, { onEvent, ...CallOptions })` 复用 `http.request` 桥方法与 `http` 权限/origin/path scope；只有页面会话可用，script 会话返回 INVALID_CONTEXT。宿主仅在 2xx 且 `content-type` 为 `text/event-stream` 时逐 chunk 读取：增量 UTF-8 解码、忽略 `:` 注释与 `event:`/`id:`/`retry:` 字段、多行 `data:` 以换行连接、空行触发事件并识别 `[DONE]`；每约 30 毫秒、512 字节或 8 条事件批量发送会话事件 `http-stream`，payload 为 `{ requestId, events: string[] }`，每个元素是一条事件的 data（不含 `data: ` 前缀，`[DONE]` 原样交付）。事件只投递给 UI 会话；SDK 在发起调用前订阅并按 requestId 过滤，Promise resolve/reject 时立即取消订阅。成功流式响应仍返回 `HttpResponse`，`body` 是累计的原始 SSE 文本（受 `maxResponseBytes` 限制，默认 1 MiB、最大 4 MiB），每个事件与最终全文都执行凭据脱敏。由于会话事件是 fire-and-forget 的 eval、与 IPC 响应没有顺序保证，最后一批增量可能晚于 resolve 到达，插件必须用最终 `body`（如 `parseFullStream`）重建文本覆盖显示，增量只负责实时展示。块间空闲超过 `idleTimeoutMs`、总时长超过 `timeoutMs`、累计字节超过限额分别返回 TIMEOUT、TIMEOUT、QUOTA_EXCEEDED；AbortSignal 取消与 SDK 侧调用期限会发送 `bridge.cancel` 停止并立即 drop 连接；invocation 替换与会话结束不发送 `bridge.cancel`，由宿主循环中的 `ensure_active` 检测后终止连接。非 2xx 不发送增量，完整读取错误体（受限额）后按普通 `{status, headers, body}` 返回，由插件展示状态码/错误；2xx 但非 SSE 也完整读取文本，插件在未收到增量时按普通 JSON 回退解析。翻译插件按此协议使用 OpenAI 兼容与 Anthropic 的流式响应；页面 CSP 仍禁止插件直接连接外部地址。

插件未获 process:terminate 授权直接返回 PERMISSION_DENIED，不泄露目标信息；已获授权但操作系统拒绝结束，返回 TerminateResult 的失败原因与手动命令。结束进程的出生标识不一致返回 TARGET_CHANGED，不继续杀新进程。无法结束返回 terminated=false 与原因、经数字 PID 构造的本机 shell 手动命令；普通/强制结束及系统保护进程的实际支持由平台能力决定，不自动提权。

Windows 进程引用使用 `windows-filetime:<创建 FILETIME 十进制整数>`，清单查询返回能够复核出生标识的活动进程；无法读取进程标识的条目不发布。名称来自已打开的原进程句柄，读取端口期间持有句柄以避免 PID 复用；端口包括 IPv4/IPv6 TCP 本地端点及 UDP 绑定端点。工作集内存由 GetProcessMemoryInfo 读取，句柄权限不足时该字段缺省而不影响列表。任一端口表读取失败标记 `portsAvailable=false`，按端口筛选时明确报错。正常结束只向目标可见顶层窗口发送 WM_CLOSE，不关闭隐藏框架窗口；无窗口或拒绝关闭不自动升级为强制结束。强制结束使用已复核的进程句柄；两种模式均最多等待三秒确认退出。PID 0/4、Sol 自身及其子进程由宿主保护；手动命令也包含出生时间复查，宿主不执行该命令。macOS/Linux 的代码进展与未验收项见下文。

macOS/Linux 的网卡与 IP 查询已接入 getifaddrs，保留接口状态、回环标识、地址族和 IPv6 link-local zone。进程服务已接入原生快照与端口查询，工作集内存来自 sysinfo：Linux 引用为 `linux-proc:<boot ID>:<启动 tick>`，macOS 为 `macos-proc:<启动秒>:<微秒>`；正常结束使用 SIGTERM，强制结束使用 SIGKILL，Linux 通过 pidfd 发送；macOS 使用运行时可用的 proc_signal_with_audittoken，缺少该接口时返回 terminated=false 和手动处理提示，不按 PID 自动发信号。结束前复核身份，保护 PID 0/1、root、其他用户及 Sol 自身和子进程；无法确认退出时返回失败。手动命令需要 Python 3，并复核出生标识。两平台已通过完整应用目标检查与应用/测试程序链接，原生执行仍待实测，不能以 Windows 的公共解析测试代替。

### 6.10 截图、长图与 OCR

**范围：截图、长图、录屏与 OCR 均已通过 `@sol/sdk` 导出。** `screen.*` 与 `ocr.recognize` 按本节契约提供，官方截图（`com.sol.screenshot`）与录屏（`com.sol.screen-recorder`）插件已接入；每个 capability 仅在对应平台真实流程通过后报告 `supported=true`。`browser.open` 已移除，改用 `system.openUrl`。

| API                      | 参数与返回                                 | 约束                                                                                          |
| ------------------------ | ------------------------------------------ | --------------------------------------------------------------------------------------------- |
| screen.sources           | → CaptureSource[]                          | screen:capture 或 screen:record；列显示器/可捕获窗口                                          |
| screen.createSelection   | CaptureSelectionRequest → CaptureSelection | 仅 ui 用户操作触发；screen:capture 或 screen:record；校验实际来源与物理矩形后签发会话绑定句柄 |
| screen.capture           | CaptureOptions → ImageInput                | screen:capture；捕获已选择且有效目标；包括窗口/全屏/区域                                      |
| screen.pickColor         | assetId/point → Color                      | 只读取获准图像，越界 INVALID_ARGUMENT                                                         |
| screen.scroll.start      | ScrollCaptureOptions → state               | screen:capture；auto/manual，创建原生拼接任务，超出上限停止并反馈                             |
| screen.scroll.get        | taskId → state                             | 仅本插件任务；用于重建页面                                                                    |
| screen.scroll.finish     | taskId → ImageInput                        | 停止采集并完成拼接；重复 finish 返回同结果，不追加帧                                          |
| screen.scroll.cancel     | taskId → void                              | 取消并释放临时帧，幂等                                                                        |
| screen.scroll.onProgress | taskId/state 回调                          | 帧数/高度/状态，不传原始帧                                                                    |
| ocr.recognize            | assetId/OcrOptions → OcrResult             | ocr:recognize；本地引擎，返回文本、块 ID、bounds、可选 confidence                             |

截图/录屏插件可以使用 `presentation: "overlay"` 的 ui 指令自定义选区、标注工具栏和控制条。宿主创建 overlay 窗口并管理多屏、DPI、焦点、Esc、超时与销毁；插件只在内容区绘制，像素捕获、目标句柄和录制任务仍通过 `screen.*` 获取。overlay 不代表插件获得直接读屏或创建任意窗口的能力；关闭 overlay 不结束宿主录制任务，插件必须使用任务查询与恢复接口。自定义选区通过 `screen.sources` 取得来源，将选区转换为桌面物理像素后调用 `screen.createSelection({sourceId, mode, rect}, {invocationId})`；宿主校验能力/系统权限、当前来源与坐标后签发 CaptureSelection，再交 capture、scroll 或 record 使用。region 的 rect 必须完整位于来源 bounds 内，window/display 的 mode 须与来源类型一致且 rect 等于完整 bounds；来源失效返回 TARGET_UNAVAILABLE，越界或类型不符返回 INVALID_ARGUMENT，不接受任意 targetId 或修改已签发矩形。捕获时仍按既有隐藏相关窗口与目标有效性规则处理。宿主不提供通用选区界面：插件若需要交互选区，应使用 overlay 在内容区自行绘制，再调用 `screen.createSelection`。

当前 overlay 提供宿主悬浮窗口的内容区，还不是覆盖整个桌面的透明选区遮罩。全屏或跨屏透明界面需要宿主扩展窗口边界与透明支持。插件可以自主编排选区、标注、截图后处理与录制控制流程；现有 SDK 没有原始视频帧、音频流或任意原生辅助程序接口，因此跨平台采集、编码和音画同步仍由宿主实现，不能仅凭 overlay 在插件内替代这些底层能力。

auto 由宿主尝试滚动目标并采集；manual 监听用户实际滚动后采集，使用重叠区域配准/去重。开始时绑定目标并给出可见停止/取消控制，动态内容无法配准、不可滚动、权限不足明确提示。手动模式不能宣称可无误拼接任何页面。

Windows 长图已接入独立 Rust 任务。自动模式绑定原窗口、进程出生标识、物理边界与 DPI，定向发送滚轮消息，目标被遮挡或改变时拒绝继续；手动模式监听目标的真实滚轮、拖动和导航键，Esc 取消。配准保留原始宽度，去除重叠和已采集内容的向上回看，固定顶部与底部各最多保留一个视口的四分之一；匹配不唯一或动态内容变化返回 PROVIDER_ERROR。默认高度为 20000 像素，并按实际宽度收紧至 32 Mi 像素总量；达到上限停止并保留已采集结果，进度反馈 QUOTA_EXCEEDED。停止完成 PNG 封装后 finish 返回会话获准资产，重复调用返回同一结果。

任务归属插件，创建页面关闭或 invocation 替换后继续；同插件新页面持 taskId 查询并完成，跨插件拒绝。开始提交前取消会清理任务；完成结果由任务独立持有，cancel 撤销任务持有但保留已授予页面的资产。导出取消或失败不标记已保存；成功导出后可禁用、更新、卸载或退出。活动任务与未保存结果阻止这些操作并明确提示先保存或取消，后台清理尚未结束时也不切换包。Windows 已通过真实自动长图 1600 像素拼接、手动方向键及向上回看去重、尺寸上限、原生 Esc 清理，并验证创建页关闭后继续、重复完成、资产隔离、保存与禁用保护；多屏/DPI、性能和其他平台仍待验收。

OCR 在宿主后台执行，对获准资产/region 校验后调用本地模型；缺语言模型返回明确原因。OCR 块保留稳定 ID 与原 bounds，便于调用方关联后续处理结果。马赛克是合成像素操作，不保证恢复不可逆的模糊操作；对必须隐藏的文字支持实色遮挡。

macOS OCR 使用 Vision 的本地文字请求，按实际支持的语言选择模型，并把左下角起的归一化区域换算为资产左上角像素。Linux OCR 使用本机 `/usr/bin/tesseract` 与已安装语言数据，PNG 通过标准输入传递，不使用 shell、临时图片或在线服务；缺引擎或指定模型返回 NOT_FOUND，不用另一语言静默替代指定语言。无指定语言时优先英语模型，没有英语时选首个实际文字模型，排除仅检测方向的 osd。两平台先把透明像素合成到白色；识别设置十秒取消预算，Linux 子进程输出最多 1 MiB，结果仍经过资产、区域与调用身份复核。Linux 发行版需提供 Tesseract 5 与所需语言包，宿主不自动下载模型。macOS Vision/Keychain/网卡以及 Linux OCR/网卡的独立目标编译检查已通过，整个应用构建与真实桌面流程仍待验收。

当前 Windows 来源、选区签发、宿主覆盖层与 WGC 截图代码已接入。宿主拒绝小数、负尺寸、溢出和额外字段；region 须在来源内，完整窗口/显示器模式须等于实际 bounds，截图及原始帧限制 32 Mi 像素。来源保留原始 WGC 对象并监听关闭，同时复核显示器设备、进程出生标识、完整窗口边界与显示器缩放；刷新时仅复用仍有效且几何未变的来源 ID。句柄绑定当前 session 与 invocation，每调用最多 128 项，请求取消后不继续签发，会话销毁撤销授权。WGC 按真实 ContentSize 和 RowPitch 复制区域并处理预乘 alpha，不缩放伪造帧；硬件设备失败时尝试 WARP，光标选项不支持会明确反馈，取帧和 GPU 读取合计三秒超时。截图片段经既有临时资产导入与启动清理流程管理。

宿主选择器每个显示器建立独立透明覆盖层，使用该覆盖层实际视口尺寸换算物理坐标；支持区域拖选、窗口与整屏、方向键移动、Ctrl + 方向键调整大小、Shift 加速、Enter 确认和 Esc 取消。覆盖层只获就绪、取消和选区提交命令权限，提交后仍复核真实来源；全宿主最多一个选择器，旧 invocation、取消、超时或关闭会销毁覆盖层，恢复窗口前复核原会话归属及用户隐藏状态。Windows 六项原生用例已通过窗口和物理区域像素、覆盖层键盘选区、Esc/旧调用清理、授权与资产隔离和移动目标失效；多显示器负坐标与性能仍待验收；Windows screen:capture 已按运行时 WGC 短帧结果报告支持状态。macOS/X11 后端与 Wayland 门户的实现、边界和验证情况见下文。图片置顶行为见 4.2。

Linux X11 捕获已接入 XRandR 显示器、实际窗口与 XComposite 窗口像素；区域、选区授权和工具层隐藏沿用宿主服务。每次取帧前后复核窗口出生标识、可见性、物理边界和缩放；按真实位深、RGB 掩码、行填充和字节序解码，透明窗口转换为直通 RGBA，光标从 XFixes 的实际像素合成。自动长图向选区位置的真实子窗口发送滚动事件，不移动用户光标；手动模式监听目标相关的 XI2 滚轮、拖动和滚动键，Esc 取消，仍复用既有配准、去重、资产与任务保护。X11 响应等待有期限，取帧仍执行调用取消检查；运行时能力查询只采集内存短帧并查询输入接口，不滚动或向外部应用发送探测输入。Linux 模块及测试已通过目标 Clippy，原生像素、桌面输入、多屏/DPI 和性能尚未实测；Wayland 与录制实现见下文。

macOS 应用最低系统版本恢复为文档要求的 12.0；ScreenCaptureKit 在 12.3+ 按需运行时加载，12.0–12.2 的捕获能力返回明确原因，不因缺少框架阻止宿主启动。单次截图复用 SCStream 首帧，显示器和独立窗口沿用实际边界、身份及缩放复核；12.3/13 从原生显示模式计算 backing scale，窗口按相交面积最大的显示器确定缩放，14+ 使用过滤器的 pointPixelScale/contentRect。阴影配置等 14+ 属性只在对应版本调用。输出须等于选区实际像素尺寸，按真实 stride 解码 BGRA，预乘 alpha 转直通，不用缩放掩盖尺寸变化。启动、首帧与来源复核共用三秒预算，取消与超时后迟到回调不发布结果；停止等待原生回调，Drop 清理不发布图像。

macOS 自动长图按选区位置复核实际最前窗口，向目标 PID/窗口定向发送滚动事件，不移动光标；应用拒绝时通过既有无变化检测提示手动模式。手动模式使用独立线程的 listen-only 原生事件 tap，仅保存目标滚动、拖动和滚动键的变化标记及 Esc/监听失败状态，不保存输入正文；CF 对象和回调上下文在该线程销毁。空闲来源复核最多每秒一次，实际取帧仍逐次复核；自动模式也需要输入监控权限以接收取消信号。捕获及长图沿用宿主选择、授权、隐藏、拼接、任务与资产服务。Mac ARM64 模块及新增测试已通过目标 Clippy，实际像素、事件路由、权限交互与完整应用构建仍待验证。

macOS 持续帧已接入 SCStream，按所选帧率配置采集，私有串行队列只保留最新 Complete 帧；校验缩放、BGRA、尺寸与时间戳，CVPixelBuffer 只读锁定后按 stride 解码。来源继续复核，静止画面复用已核验帧；录制时钟与原生 PTS 共用 CMClock host clock，时间单位为 100 ns。显示器过滤 Sol 应用，后续新建的控制窗口也不进入采集。显式暂停/停止等待系统回调并反馈失败，取消或迟到启动也会清理流；Drop 清理不发布图像。单次截图和长图取帧也使用同一流实现，避免依赖 14 才提供的截图接口。代码和测试已通过 Mac ARM64 目标 Clippy，持续流、排除效果、旧版本与多屏缩放及性能仍待原生实测。

Windows OCR 使用系统本地语言模型，在后台线程识别会话获准的 PNG/JPEG/WebP 资产，不访问网络。默认采用用户首选语言，缺少匹配的首选语言时采用实际安装的第一个模型；指定语言缺模型返回 NOT_FOUND 并提示安装。region 使用图像物理整数坐标，越界、溢出、小数和额外字段拒绝；返回逐词块、稳定 ID 和原图 bounds，裁剪区域的坐标偏移还原到原图。透明像素先合成白底，不识别隐藏 RGB；不缩放超过引擎 MaxImageDimension 的图像，返回 QUOTA_EXCEEDED，调用方可先裁剪。十秒识别超时、取消、调用替换或资产撤销后不发布结果。host.getCapabilities 对宿主生成的真实数字图像运行本地识别，通过才报告 ocr:recognize 的 supported=true；authorized 单独反映插件授权。macOS/Linux 使用上文的本地 OCR 后端。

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

显式 record.cancel 在提交取消状态后异步等待原生线程清理完成，成功返回即可重新启动录制。等待最多三十秒，超时说明资源仍在释放，启动与插件管理继续保护尚未退出的原生线程，不提前标记完成或创建第二路录制。

macOS 与 Linux 已接入 H.264/AAC MP4 和 GIF 代码；Linux 支持 X11 独立窗口，显示器录制在桌面提供独立背景与窗口合成接口时排除 Sol。两平台沿用宿主任务、资产、生命周期、控制授权与恢复服务；暂停停止原生流，恢复先准备候选来源、音源和首帧，再从已编码末尾续接。macOS 使用 AVAssetWriter 像素缓冲池与独立 PCM 缓冲区，AAC 为 48 kHz 双声道、128 kbps，按累计样本数生成时间戳；结束后原生解码核验。容量超限复制完整独立 H.264 帧与不超过视频末尾的 AAC 访问单元，保留 priming 信息；过短前缀放不下有效音频单元时保留视频。候选符合实际容量且可解码后再替换，最终时长同步缩短。

macOS 最低支持版本为 14.0：系统音采用独立 ScreenCaptureKit 流，采集系统输出并排除 Sol 自身音频；麦克风使用独立的 AVCaptureAudioDataOutput 回调类并通过 synchronizationClock 换算为 CMClock host clock。采集包在原生内存复制为双声道 float32，再按既有混音时间轴应用独立开关、音量与暂停续接。采集队列限制为一秒，时间间断、设备断开及权限撤回明确失败；候选准备失败保留原配置，原流停止失败终止任务并反馈。在开始采集之前或已暂停时可申请麦克风权限，录制中的未授权启用请求立即反馈并保留配置，避免授权对话框阻塞录制时钟。能力探测与设备列表查询不弹授权。

Linux 使用 GStreamer 1.20+ 原生 appsrc 管线封装 MP4：RGBA 独立复制并将透明度合成黑色，软件 x264 编码关闭重排序且每帧独立，float32/48 kHz/stereo 编码为 AAC；按实际字节和一秒时间限制 appsrc 缓冲。容量超限以 qtdemux/parse/mux 复制完整压缩前缀并验证解码，不做二次有损编码。音源从 libpulse 查询，原生 monitor 与麦克风分别选择，PulseAudio 或 PipeWire 的 PulseAudio 兼容服务经 pulsesrc 采集并重采样至双声道 48 kHz；管线固定使用独立 monotonic clock，校准至宿主时钟。依赖安装要求见技术栈指南；没有编码插件或音频服务时报告具体原因。

Linux X11 显示器录制用 XRender 在服务器上将背景 pixmap 和 XComposite 窗口像素按叠放次序合成至独立结果，XRes 核对窗口所属进程并跳过 Sol、其子进程和所属窗口管理器外框；窗口 Shape 与透明度进入合成。缺少独立背景、XRes、XComposite、XRender 或 Shape 时明确拒绝并提示选择独立窗口。该结果不包含合成器额外绘制的阴影等效果；原生排除像素测试需在隔离 Xvfb/Xephyr 执行，当前仅通过目标编译。

Wayland 下屏幕捕获、录屏与滚动截图当前均不可用：`screen.sources` 返回空列表，能力探测与权限申请直接返回 `UNSUPPORTED_FEATURE`，不会触发门户弹窗。定向滚动、目标输入监听和任意前台窗口回贴同样明确返回不支持。

macOS/Linux 每路音源在固定后台线程内准备、读取和停止，原生对象留在创建线程；待提交候选持续校验并丢弃 PCM，两路健康后重查调用授权、排空旧混音并串行替换。候选失败或请求取消保留旧配置，退休音源异步停止，停止错误终止任务；退出时先通知所有音源再等待线程回收。普通控制按次序等待准备，停止可抢先处理。传输与混音各有一秒上限，完整音频包超过当前混音容量时留在传输队列；视频积压从下一帧到期时刻计算，避免将 1 fps 的正常等待算作积压。线程测试使用不可跨线程的原生对象替身，并覆盖慢准备期间旧音源继续、取消后清理、停止失败和缓冲边界；真实两平台慢设备和暂停/停止仍待实测。

GIF 录制不枚举音源；其他格式音源查询失败时说明原因、禁用音频控件，并保留暂停、停止和结果保存入口。运行时分别探测真实帧、GIF/H.264/AAC 编解码与音源，授权仍单独判断。macOS 编解码、压缩前缀与音源测试已通过 ARM64 完整应用/测试目标检查及真实 SDK 链接，Linux 管线、音源与测试已通过 x86_64 完整应用/测试目标检查及真实 GTK、WebKit、GStreamer、PulseAudio 系统库链接；两平台测试程序尚未原生执行。Windows 跨编译与链接不等于实际桌面、权限或编解码验收通过。

Windows screen.record.devices 已接入实际活动音频端点查询，返回系统播放端点（system）与麦克风输入端点（microphone）的原始设备 ID 和名称，读取前后复核活动状态，不发布已拔出的设备。macOS 13+ 返回一个系统输出音源 macos-system-output（不含 Sol）和当前连接且未挂起的原生麦克风 uniqueID/名称；实际打开时再次复核类型与状态。Linux 从音频服务查询原生名称及 monitor 身份，ID 为 pulse:<服务 cookie>:<source index>:<source name>；显式旧 ID 或类型不匹配时拒绝，不回退到默认设备。系统音默认选当前默认 sink 的 monitor，麦克风默认源必须为非 monitor，否则提示选择具体设备。查询要求 screen:record，UI/QuickJS 共用，拒绝额外参数。端点枚举、短时实际采集与完整录制分别验证；媒体能力按运行时样本结果报告，插件授权独立判断。

Windows 录制线程已连接持续 WGC、WASAPI 双音源与本机编码器，原始帧不经过 JS。Media Foundation 将 RGBA 帧转换为 H.264 MP4，并将 48 kHz 双声道 PCM 编码为 AAC；封装结束后用系统 Source Reader 解码验证。GIF 显式封装并检查落盘错误，累计时间戳分配厘秒时长。MP4 为 1–60 fps 且要求偶数宽高；GIF 为 1–50 fps，禁止音轨，开始前拒绝不支持的参数。软件混音按 QPC 时基对齐两路，分别应用开关与音量、去除重叠、补齐空隙并限制幅度。暂停关闭采集流，恢复重新建立时基并从已编码视频末尾续接。控制命令串行执行，切换设备先创建候选流，标注先校验并生成缓存图层；候选失败保留旧配置。已接入 start/getCurrent/get/setAudio/setAnnotations/pause/resume/stop/cancel 与进度事件；stop 合并封装，验证后将结果资产与 recording_task 的持久引用在同一事务中提交。成功导出释放当前槽位，取消移除任务持有但保留页面已有资产授权。备份包含录制恢复记录并校验资产归属；卸载保留数据时保留已完成结果，移除数据时先清引用。启动将未完成任务标记失败，清理受控临时文件并保护已封装结果。相关 Sol 窗口采用可恢复的原生捕获排除租约。

Windows MP4 解码核验按实际样本的可见区域与 stride 读取像素，裁去 H.264 宏块补齐行列，保持原始选区尺寸与边缘。无标注时借用采集帧，存在标注时才复制合成；GIF 只在需要可变像素时取得副本，MP4 将 RGBA 直接转换到独立 Media Foundation 样本缓冲区。半透明像素合成到黑色背景，已提交帧不引用后续可修改的采集缓冲区。真实编解码回归覆盖非宏块尺寸、四边像素、透明度与源图修改后的旧帧；编码器性能测量与完整 WGC 采集性能分别记录。

stop 返回临时结果资产，插件可先预览再调用 assets.export。导出取消或失败时保留结果，重启后可通过 getCurrent 恢复。成功导出或明确调用 cancel 放弃结果后释放槽位。托盘只为录制中或已暂停的任务提供停止入口，预览和保存由插件页面处理。

GIF 按帧预编码 LZW 后检查 128 MiB 资产预算，包含本地调色板、分块与 trailer；下一帧放不下时不写入任何该帧字节，停止并封装此前内容。MP4 达到落盘预算后停止接收视频帧，补齐已有视频对应的音频并完成封装；若编码器缓冲或容器尾部使最终文件超限，原生复制 H.264/AAC 压缩样本，保留原媒体类型、序列头与解码时间戳，封装较短前缀。视频在下一独立解码点前结束以保留完整 GOP，没有可用边界时保留首个独立帧；音频只复制结束时间不超过视频的完整 AAC 包。按实际封装大小重试，验证可解码后原子替换，不做二次有损编码。该补救仅保留此前内容，快照时长同步缩短；真实 128 MiB 预算的逐帧颜色和封装耗时测量见实施记录。此类有效结果的 state 为 completed，error.code=QUOTA_EXCEEDED 表示容量停止原因，resultAssetId 仍有效，重复 stop、预览、保存及重启恢复继续可用。单帧与容器无法放入预算或封装失败时明确返回错误，不将截断或未封装文件当作有效结果。

活动录制在 512 MiB 插件资产总量中预留完整的 128 MiB 结果预算，剩余容量不足时在开始采集前拒绝；普通资产导入也计入活动任务预留，不能占用这份预算。完成资产及任务引用在同一事务中提交并释放预留；提交失败保留原预留，取消、失败状态持久化或启动中断恢复后释放。该预算限制持久资产，编码器及容量补救的临时文件另行清理；真实 WGC、保存取消与再次保存已通过；真实容量样本保留与逐帧解码证据见实施记录，完整任务达到容量后的桌面交互仍待验收。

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
| secrets:read                            | getSecret；HTTP auth 注入只用自己声明的凭据并要求 http scope                                                                               |
| icons:read                              | icons.resolve，来源为应用/默认浏览器/系统/获准路径及插件标识；process 来源同时要求 process:list                                            |
| assets:export                           | assets.export                                                                                                                              |
| clipboard:read / write                  | 当前内容读取/监听 / 写入                                                                                                                   |
| clipboard:history / paste               | 历史查询维护 / 目标恢复与粘贴；paste 需要两者                                                                                              |
| network:interfaces                      | 网卡与本机 IP                                                                                                                              |
| http                                    | origin/path 范围内的代理请求，配置来源变更重新授权                                                                                         |
| process:list / terminate                | 进程与端口快照 / 结束已验证目标                                                                                                            |
| system:lock / sleep / empty-recycle-bin | 三个固定系统动作，每项独立授权                                                                                                             |
| system:open-url                         | 用默认浏览器打开宿主校验的 http/https 链接，不执行任意命令                                                                                 |
| workspace:read / open                   | 读取编辑器最近工作区 / 用对应编辑器打开工作区                                                                                              |
| screen:capture / record                 | `screen.*` 截图、滚动长图、取色与录屏控制（已随官方截图/录屏插件导出）                                                                     |
| input:listen / simulate                 | `input.*` 键盘/鼠标活动监听与模拟输入                                                                                                      |
| schedule:manage                         | `schedule.*` 插件定时任务注册与查询                                                                                                        |
| search:suggest                          | `search.*` 主搜索框动态建议提供                                                                                                            |
| ocr:recognize                           | 对获准图片进行本地 OCR                                                                                                                     |
| commands:call                           | open/call，限定目标 commandId 范围并转授必要输入资产                                                                                       |

错误码含 PERMISSION_DENIED、OS_PERMISSION_DENIED、INVALID_ARGUMENT、INVALID_CONTEXT、NOT_FOUND、CONFLICT、CANCELLED、TIMEOUT、UNSUPPORTED_PLATFORM、UNSUPPORTED_FORMAT、NETWORK_ERROR、PROVIDER_ERROR、QUOTA_EXCEEDED、IO_ERROR、TARGET_CHANGED、TARGET_UNAVAILABLE。details 只含可展示的脱敏数据，禁止 key、授权头、剪贴板正文或无关用户路径。

script 进程启动失败、异常退出或协议帧非法返回脱敏错误，不把 stderr、堆栈或本机路径直接展示给调用方；超时与取消分别使用 TIMEOUT、CANCELLED。宿主不得把崩溃当成功，也不得在进程未就绪时发送 invoke。UI 专属方法在 script 下返回 INVALID_CONTEXT，而不是伪造空结果。

log.debug/info/warn/error 接收文本与可选 JsonObject，所有会话可用；宿主按插件和 session 标记来源，设置日志等级、条目大小及速率上限，超限丢弃并汇总提示。日志不参与业务完成，禁止 key、认证头、剪贴板正文和未授权路径；后端仍作敏感字段脱敏，不能仅依赖插件自觉。

当前宿主日志等级默认为 Info，debug 受同一过滤器控制。每条序列化记录最多 4 KiB；滚动一分钟内每插件最多 60 条，宿主合计最多 300 条，跨页面和调用共享。超限记录丢弃，首次提示并按分钟汇总后续丢弃数量，不影响业务结果。记录使用 JSON 转义换行和控制字符，来源从实际会话取得。宿主递归脱敏凭据、认证头、剪贴板与路径字段及字段名中的路径，正文过滤常见凭据形式、URL、绝对路径和当前调用的输入文本；这些过滤不替代插件不得发送敏感内容的要求。

### 6.13 文件与通知

| API               | 参数与返回                                      | 权限与约束                                                            |
| ----------------- | ----------------------------------------------- | --------------------------------------------------------------------- |
| files.select      | FileSelectOptions → PathItem[]                  | ui 用户操作触发原生选择器，取消返回空数组；仅授予所选项及显式目录范围 |
| files.list        | pathToken、relativePath → FileEntry[]           | files:read；列出获准目录下最多 1000 个非链接条目，目录优先            |
| files.readText    | pathToken、relativePath → string                | files:read；读取获准根下 UTF-8 文本，受大小上限约束                   |
| files.writeText   | pathToken、relativePath、text、overwrite → void | files:write；默认拒绝覆盖，原子写入，禁止越界及包外符号链接           |
| files.reveal      | pathToken → void                                | files:read；在文件管理器定位获准路径，不执行 shell                    |
| notification.show | title、body → void                              | notifications:show；纯文本、速率限制、系统拒绝明确反馈                |

files 的令牌由宿主选择器签发并绑定插件、会话、读写模式及目录边界，不接受 displayPath 冒充授权；相对路径必须在真实根内，文件更换或符号链接变化时重新校验。目录写入不使用任意 shell；二进制内容继续经资产服务导出。files.writeText 的覆盖由调用方显式请求且需令牌允许。

文件调用传捕获的 invocationId，宿主先校验调用有效性；读取失败、权限不足、路径变化或磁盘写入失败返回结构化错误。通知不携带私密配置，正文由插件自行脱敏并由宿主限额处理。

当前通知标题限制 1–80 字符，正文最多 1024 字符，不接收 NUL 或额外字段。每插件每分钟最多 10 条，宿主合计最多 30 条；限额跨页面和调用共享，失败不输出正文。通知提交走原生通知服务，系统的免打扰或展示策略不由插件控制。Windows 的 `system.run` 直接路由三个固定 Win32 动作；各动作使用独立授权，不执行任意 shell。清空回收站前显示宿主确认框，确认后重新检查会话、调用与授权；取消或调用被替换不执行清空。睡眠仅临时启用当前进程已具备的所需权限，提交后恢复原权限。macOS 已接入固定 osascript 系统动作与 pmset 睡眠，Linux 已接入 login1 会话锁定/睡眠与 GIO 回收站清空；共用宿主确认、授权及调用复核。macOS 的自动化用途在 Info.plist 声明，系统拒绝不会被记为成功；两平台已通过完整应用目标检查与链接，系统动作仍待原生实测。

### 6.14 开发工具与预览

| API                     | 参数与返回                                   | 权限与约束                                                                                                                     |
| ----------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| developer.createProject | PluginProjectOptions → PluginProjectInfo     | developer:manage；在所选父目录下按插件 ID 建工程目录（父目录无需为空），同名非空目录拒绝；写入内置模板与 vendor 依赖，失败回滚 |
| developer.projectInfo   | root → PluginProjectInfo                     | developer:manage；只解析清单元数据，未构建工程也可读取                                                                         |
| developer.updateProject | root、PluginProjectPatch → PluginProjectInfo | developer:manage；预览中禁止改 ID，图标支持预设或已选图片令牌                                                                  |
| developer.register      | root、origin → pluginId                      | developer:manage；宿主确认授权；origin 仅限本机 HTTP，HMR 界面直连该来源                                                       |
| developer.reload        | pluginId → void                              | developer:manage；仅更新快照内容，入口身份与授权范围不可变                                                                     |
| developer.stop          | pluginId → void                              | developer:manage；移除开发注册与宿主快照，保留工程、配置与存储                                                                 |
| developer.validate      | root → ManifestDiagnostic[]                  | developer:manage；按发布口径校验清单、入口与构建产物                                                                           |
| developer.package       | root、destinationToken → PluginPackageResult | developer:manage；先构建校验，再向获准目录写 `<id>-<version>.zip`                                                              |
| developer.reveal        | root → void                                  | developer:manage；在文件管理器定位工程根目录（Windows 去掉 `\\?\` 扩展前缀），不执行 shell                                     |

插件桥将所有 `developer.*` 方法统一路由到开发者工具 dispatcher，再由 dispatcher 拒绝未知方法；新增桥方法不需要再维护桥内白名单。

开发注册不能声明 `developer:manage`，也不能覆盖同 ID 的正式安装；注册写入私有 `development_plugin` 表并作为独立快照位于 `plugins/<id>/dev-<uuid>`，重启只加载该快照。界面入口置于 `dist/` 时，开发来源按根路径映射（如 `dist/index.html` → `<origin>/index.html`）；没有开发来源时使用本地构建产物，缺少界面入口会拒绝注册。远程来源能力仅对 `plugin-session-*` WebView 生效，且来源必须是 `http://127.0.0.1:<port>` 或 `http://localhost:<port>` 的裸来源。开发插件在启动器与插件管理中显示 DEV 徽标，市场更新与跨来源替换不适用；宿主重启后若开发服务器未运行，界面页会按网络失败处理，需重新启动服务器或停止预览。

### 6.15 最近工作区

| API              | 参数与返回                                             | 权限与约束                                                                                                                                                                                                                   |
| ---------------- | ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| workspace.recent | → RecentWorkspacesResult                               | workspace:read；扫描 VS Code、VS Code Insiders 与 IntelliJ IDEA 的最近工作区，单个来源失败通过 warnings 返回                                                                                                                 |
| workspace.open   | OpenWorkspaceRequest（source、path、newWindow?）→ void | workspace:open；路径必须存在，默认强制用编辑器新窗口打开；依次尝试安装目录可执行文件、PATH 中的 `code` / `code-insiders` / `idea` 命令、已注册的 `vscode://` 协议；协议未注册或全部失败时返回带安装指引的 `EDITOR_NOT_FOUND` |

最近项目来自编辑器自身的工作区记录：VS Code 读取 `workspaceStorage/*/workspace.json` 的 `folder` 或 `workspace` file URI，以文件修改时间排序；IDEA 兼容两代 `options/recentProjects.xml`——旧版 `recentPaths` 列表按原顺序返回，新版（2022.3+ / 2026.x）`additionalInfo` map 的 `<entry key>` 提供路径，并从 `projectOpenTimestamp` / `activationTimestamp` 取打开时间，欢迎页 `hidden="true"` 的内置项目会跳过，`lastOpenedProject` 作为兜底且重复路径由宿主去重。已删除的路径不会返回；宿主不接受插件传入的命令行或任意协议，只允许清单声明的编辑器标识。打开动作不读取项目内容，路径失效返回 `TARGET_UNAVAILABLE`。

**命令行命令缺失 / 协议未注册**：只装了 ZIP 解压版、安装时未勾选「添加到 PATH」，或编辑器装在自定义目录时，安装目录与 PATH 命令可能都不可用，`vscode://` 也可能没注册。宿主启动顺序为「安装目录可执行文件 → PATH 中的 `code` / `code-insiders` / `idea`（Windows 还含 `code.cmd` / `idea64.exe` / `idea.bat`）→ 已注册的 `vscode://` 协议」。JetBrains **没有**官方的 `idea://open?file=` 打开项目协议，IDEA 不走 URL 回退；同时 Windows 的 `ShellExecuteW` 对未注册协议会弹出「需要使用新应用以打开此链接 / 在 Microsoft Store 中查找应用」对话框却仍返回「成功」，宿主先用 `HKCR\<scheme>\shell\open\command` 确认协议已注册，**未注册或全部启动失败即返回 `EDITOR_NOT_FOUND`，由插件在页面内提示安装**，不再弹系统对话框、也不误报启动成功。该错误的 `SolError.details` 是 `EditorInstallHelp`：`command` 是需安装的命令名，`steps` 是按当前平台给出的官方操作步骤（VS Code：安装程序勾选「添加到 PATH」，或 macOS 命令面板执行 `Shell Command: Install 'code' command in PATH`；IDEA：安装选项勾选「将 launchers 目录添加到 PATH」、Toolbox 生成 shell 脚本，或 Tools → Create Command-line Launcher），`docsUrl` 是官方文档，`reason` 区分命令缺失与命令存在但启动失败。插件窗口的 toast 会退化成系统通知，所以必须把 `steps` 渲染在页面里并提供复制与重试入口；新加的 PATH 需要重启应用才生效。

**新窗口打开**：`workspace.open` 默认 `newWindow: true`，避免打开项目时覆盖编辑器里已有的工作区。VS Code / VS Code Insiders 可执行文件使用官方 `--new-window`，协议回退（仅在该协议已注册时）使用 `windowId=_blank`；IDEA 在 macOS 通过官方 `open -n -a <app> --args <path>` 启动新实例，没有 URL 回退。IDEA 的 Windows/Linux 启动器没有官方的强制新窗口参数，窗口策略由 IDE 自身的「Reuse window for opening project」设置决定（关闭该选项即可始终新窗口），因此不传未文档化的 `-n` 以免被当作项目路径。插件可显式传 `newWindow: false` 复用当前窗口；项目管理的设置项 `openInNewWindow` 默认开启，关闭后即复用窗口。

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
  | "INCOMPATIBLE_SDK"
  | "UNSUPPORTED_PLATFORM"
  | "UNSUPPORTED_FORMAT"
  | "NETWORK_ERROR"
  | "PROVIDER_ERROR"
  | "QUOTA_EXCEEDED"
  | "IO_ERROR"
  | "TARGET_CHANGED"
  | "CONFIRM_REQUIRED"
  | "EDITOR_NOT_FOUND"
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
export interface FileEntry {
  name: string;
  kind: "file" | "directory";
  size?: number;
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
  trigger: "launcher" | "shortcut" | "plugin" | "window";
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
  focus?: boolean;
  focusHeader?: boolean;
}
export interface SubInputEvent {
  value: string;
  event: "change" | "submit" | "navigate";
  direction?: "up" | "down" | "left" | "right";
}
export interface HeaderKeyEvent {
  key: string;
  code: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
  isComposing: boolean;
  defaultPrevented: boolean;
  keyCode: number;
  value: string;
  selectionStart: number | null;
  selectionEnd: number | null;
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
    | { kind: "file-type"; name: string }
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
  stream?: boolean; // 以 SSE 增量消费；为 true 时 responseType 固定按 text。
  idleTimeoutMs?: number; // 流式块间空闲超时，1000..60000，默认 30000。
  timeoutMs?: number; // 流式总超时，1000..300000，默认 120000。
}
export interface HttpStreamEvent {
  requestId: string;
  events: string[]; // 每条 SSE 事件的 data，不含 "data: " 前缀。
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
  memoryBytes?: number | null; // 工作集字节数；无法读取时为 null。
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
  bounds: Rect; // coordinateSpace 内的物理像素；默认桌面坐标，允许负原点。
  scaleFactor: number;
  coordinateSpace?: "source";
  cursorIncluded?: boolean;
}
export interface CaptureSelectionRequest {
  sourceId: string;
  mode: "region" | "window" | "display";
  rect: Rect; // 来源 coordinateSpace 内的物理像素，由宿主校验后签发 targetId。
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

### 文件类型

```ts
export interface FileSelectOptions {
  mode: "file" | "directory";
  multiple?: boolean;
  access: "read" | "read-write";
}
```

### files/types.ts

```ts
export interface FilesAPI {
  select(options: FileSelectOptions, call: CallOptions): Promise<PathItem[]>;
  list(pathToken: string, relativePath: string, options: CallOptions): Promise<FileEntry[]>;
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

### developer/types.ts

```ts
export type PluginProjectKind = "ui" | "script" | "mixed";
export type PluginProjectLanguage = "ts" | "js";
export type PluginProjectFramework = "vue" | "react" | "preact" | "svelte" | "solid" | "vanilla";

export interface PluginProjectOptions {
  /** 保存位置（父目录）：工程创建在 `<parent>/<id>`，父目录无需为空。 */
  parent: string;
  id: string;
  name: string;
  description?: string;
  kind: PluginProjectKind;
  language: PluginProjectLanguage;
  framework: PluginProjectFramework | "base";
  icon?: string;
  iconToken?: string;
}

export interface PluginProjectPatch {
  id?: string;
  name?: string;
  description?: string | null;
  version?: string;
  icon?: string;
  iconToken?: string;
}

export interface PluginProjectInfo {
  root: string;
  id: string;
  name: string;
  description: string | null;
  version: string;
  iconUrl: string;
  kind: PluginProjectKind;
  language: PluginProjectLanguage;
  framework: string | null;
  built: boolean;
  development: { origin: string | null } | null;
}

export interface ManifestDiagnostic {
  path: string;
  message: string;
  severity: "error" | "warning";
}

export interface DeveloperAPI {
  createProject(project: PluginProjectOptions, options: CallOptions): Promise<PluginProjectInfo>;
  projectInfo(root: string, options: CallOptions): Promise<PluginProjectInfo>;
  updateProject(
    root: string,
    patch: PluginProjectPatch,
    options: CallOptions,
  ): Promise<PluginProjectInfo>;
  register(root: string, origin: string | null, options: CallOptions): Promise<string>;
  reload(pluginId: string, options: CallOptions): Promise<void>;
  stop(pluginId: string, options: CallOptions): Promise<void>;
  validate(root: string, options: CallOptions): Promise<ManifestDiagnostic[]>;
  package(
    root: string,
    destinationToken: string,
    options: CallOptions,
  ): Promise<{ path: string; name: string }>;
  reveal(root: string, options: CallOptions): Promise<void>;
}
```

### notification/types.ts

```ts
export interface NotificationAPI {
  show(notification: { title: string; body: string }, options: CallOptions): Promise<void>;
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
  onShow(callback: () => void): Unsubscribe;
  onHide(callback: () => void): Unsubscribe;
  onDetached(callback: () => void): Unsubscribe;
  onAttached(callback: () => void): Unsubscribe;
  onLeave(callback: (reason: "replaced" | "returned" | "closed" | "disabled") => void): Unsubscribe;
  onDispose(callback: () => void): Unsubscribe;
}
```

### ui/types.ts

```ts
export interface UIAPI {
  setSubInput(options: SubInputOptions | null): Promise<void>;
  /**
   * 调整当前插件窗口尺寸；声明值作为会话级权威尺寸，宿主初始布局以其为准，省略的边保持当前值。
   * `height` 直接指定窗口总高度；`contentHeight` 上报插件内容区实测高度，由宿主按 Header/边框
   * 精确换算窗口总高度，结果列表类插件优先使用它。
   */
  setWindowSize(size: { width?: number; height?: number; contentHeight?: number }): Promise<void>;
  onSubInput(callback: (event: SubInputEvent) => void): Unsubscribe;
  onHeaderKey(callback: (event: HeaderKeyEvent) => void): Unsubscribe;
  onDefaultAction(callback: (event: DefaultActionEvent) => void): Unsubscribe;
  toast(options: ToastOptions): Promise<void>;
  confirm(options: ConfirmOptions): Promise<boolean>;
}
```

### window/types.ts

```ts
export type HeaderMode = "host" | "none";
export type ChromeMode = "host" | "system" | "none";
export type WindowResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";
export interface WindowOptions {
  width?: number;
  height?: number;
  minWidth?: number;
  minHeight?: number;
  center?: boolean;
  resizable?: boolean;
  alwaysOnTop?: boolean;
  transparent?: boolean;
  ignoreCursorEvents?: boolean;
  minimizeTo?: "taskbar" | "tray";
  contextMenu?: ({ type: "item"; id: string; label: string } | { type: "separator" })[];
  header?: HeaderMode;
  chrome?: ChromeMode;
  title?: string;
}
export interface PluginContextMenuEvent {
  id: string;
  event: "click";
}
export interface WindowInsets {
  top: number;
  left: number;
  right: number;
  bottom: number;
}
export interface PluginWindowState {
  presentation: Presentation;
  title: string;
  header: HeaderMode;
  chrome: ChromeMode;
  visible: boolean;
  focused: boolean;
  minimized: boolean;
  maximized: boolean;
  fullscreen: boolean;
  alwaysOnTop: boolean;
  transparent: boolean;
  ignoreCursorEvents: boolean;
  resizable: boolean;
  escapeEnabled: boolean;
  bounds: Rect;
  scaleFactor: number;
  insets: WindowInsets;
}
export interface WindowAPI {
  getState(options?: CallOptions): Promise<PluginWindowState>;
  onStateChange(callback: (state: PluginWindowState) => void): Unsubscribe;
  onContextMenu(callback: (event: PluginContextMenuEvent) => void): Unsubscribe;
  hide(): Promise<void>;
  show(): Promise<void>;
  close(): Promise<void>;
  detach(): Promise<void>;
  minimize(): Promise<void>;
  maximize(): Promise<void>;
  unmaximize(): Promise<void>;
  setFullscreen(value: boolean): Promise<void>;
  setBounds(bounds: Rect): Promise<void>;
  setResizable(value: boolean): Promise<void>;
  setSkipTaskbar(value: boolean): Promise<void>;
  setAlwaysOnTop(value: boolean): Promise<void>;
  setTransparent(value: boolean): Promise<void>;
  setIgnoreCursorEvents(
    value: boolean,
    options?: { forward?: boolean; interactiveRects?: Rect[] },
  ): Promise<void>;
  startDragging(): Promise<void>;
  startResize(direction: WindowResizeDirection): Promise<void>;
  setTitle(title: string): Promise<void>;
  setHeader(options: { visible: boolean; title?: string }): Promise<void>;
  setEscapeEnabled(value: boolean): Promise<void>;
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
  pasteText(text: string, options?: CallOptions): Promise<PasteResult>;
  pasteImage(assetId: string, options?: CallOptions): Promise<PasteResult>;
  history: {
    list(query?: HistoryQuery, options?: CallOptions): Promise<HistoryPage>;
    get(itemId: string, options?: CallOptions): Promise<ClipboardHistoryItem | null>;
    remove(itemIds: string[], options?: CallOptions): Promise<void>;
    pin(itemId: string, pinned: boolean, options?: CallOptions): Promise<void>;
    onChange(callback: () => void): Unsubscribe;
  };
}
```

采集只读取已声明的格式；格式被其他进程占用或读取失败时保留上一有效快照，不发布空项或部分项，不推进监听序号，释放占用后重试。SDK 主动读取不新增历史；历史变更事件只携带通知，不携带剪贴板内容。回贴先准备全部原格式和文件租约，再写入系统剪贴板；系统拒绝恢复目标焦点或发送粘贴按键时，保留已恢复的格式并提示手动粘贴。`pasteText` / `pasteImage` 走同一回贴流程但不要求历史权限，内容写入后不进入历史；失败时同样以 `pasted=false` 返回。

### workspace/types.ts

```ts
export type WorkspaceSource = "vscode" | "vscode-insiders" | "idea";
export interface RecentWorkspace {
  source: WorkspaceSource;
  sourceName: string;
  name: string;
  path: string;
  openedAt?: number;
}
export interface WorkspaceWarning {
  source: WorkspaceSource;
  message: string;
}
export interface RecentWorkspacesResult {
  items: RecentWorkspace[];
  warnings: WorkspaceWarning[];
}
export interface OpenWorkspaceRequest {
  source: WorkspaceSource;
  path: string;
  /** 是否强制用编辑器的新窗口打开；默认 true，避免复用当前窗口覆盖已有项目。 */
  newWindow?: boolean;
}
/** 编辑器启动命令缺失时随 EDITOR_NOT_FOUND 返回的可操作指引。 */
export interface EditorInstallHelp {
  source: WorkspaceSource;
  editor: string;
  command: string;
  reason: "editor-command-missing" | "editor-launch-failed";
  title: string;
  hint: string;
  steps: string[];
  docsUrl: string;
}
export interface WorkspaceAPI {
  recent(options?: CallOptions): Promise<RecentWorkspacesResult>;
  open(request: OpenWorkspaceRequest, options?: CallOptions): Promise<void>;
}
```

### network/types.ts

```ts
export interface NetworkAPI {
  interfaces(options?: CallOptions): Promise<NetworkInterface[]>;
  getLocalIp(selection?: LocalIpOptions, options?: CallOptions): Promise<string>;
}
```

### http/types.ts

```ts
export interface HttpAPI {
  request(request: HttpRequest, options?: CallOptions): Promise<HttpResponse>;
  stream(
    request: HttpRequest & { stream: true },
    options?: CallOptions & { onEvent?: (data: string) => void },
  ): Promise<HttpResponse>;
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
    options?: CallOptions & { includeCursor?: boolean },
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
  http: HttpAPI;
  process: ProcessAPI;
  workspace: WorkspaceAPI;
  system: SystemAPI;
  ocr: OcrAPI;
  log: LogAPI;
  screen: ScreenAPI;
  input: InputAPI;
  schedule: ScheduleAPI;
  search: SearchAPI;
}
export declare const sol: SolAPI;
```

## 8. 验收

- ui 程序调用：complete 返回满足 resultSchema 的 data；非法结果拒绝提交，fail/取消/超时/页面销毁使调用方收到错误；重复提交不重复完成，旧 invocation 不能终结新调用。
- 窗口组合：`header: "host" | "none"` 与 `chrome: "host" | "system" | "none"` 按清单生效；系统 Chrome 使用原生窗口按钮，macOS 返回红绿灯安全区；固定、最小化、最大化/还原、全屏、边界、标题、Header 显隐和 Esc 行为可通过 `window.*` 控制；最小化不销毁会话。
- 媒体与覆盖层能力：`screen.*` 与录屏通过 `@sol/sdk` 导出，overlay 提交合法来源与物理矩形可截图/录屏；越界、失效来源、伪造或跨会话句柄及未授权调用均拒绝。

公共类型通过严格编译只证明签名自洽，不证明宿主实现。实现验收还需：script 与 ui 指令握手、script 进程超时/取消/崩溃清理、ui 的 embedded/detached/overlay 三形态、Header 与页面分离、窗口 Header/Chrome 组合、系统窗口按钮、固定与窗口状态、方法/schema/权限枚举对照、未授权与跨会话调用、迟到响应、订阅清理、动态命令删除、文件快照回贴、OCR、图像合成、屏幕捕获、长图与 MP4/GIF/双音源录屏；每个 capability 只有对应平台通过真实流程才返回 supported=true。

技术依据和接入见 [Tauri](./reference/tauri.md)、[原生服务](./07-技术栈使用指南.md#33-原生服务与能力状态)；宿主与数据职责见 [02](./02-技术架构设计.md)、[05](./05-数据与同步.md)。

### 图片输入的性能约束

剪贴板采集与应用图标提取在后台执行。采集先检查格式是否存在，不对缺失格式触发系统读取重试；轮询和手动粘贴按操作系统剪贴板版本共用一次采集。图片原始压缩数据和图片文件直接保存，缩略图从已解码像素生成，不进行 PNG 编码后再解码；PNG / JPEG / WebP 等实际 MIME 必须保持一致。有效快照仍引用的缓存不可由单次胶囊移除直接删除；复制内容在处理期间变化时丢弃旧结果并释放未交付资源。
