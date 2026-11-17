# @sol/sdk

框架无关的插件 SDK，通过宿主注入的桥访问插件生命周期、配置、存储、文件、剪贴板、网络和媒体能力。能力是否可用取决于宿主平台、插件权限及当前会话。

```ts
import { sol, SDK_VERSION } from "@sol/sdk";

const info = await sol.host.getInfo();
```

运行 `vp pack` 生成 ESM 与类型声明。

公共 API 与权限约定见 [插件系统与 SDK](../../docs/04-插件系统与SDK.md)。
