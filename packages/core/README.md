# @sol/core

公共契约、设置 schema 与纯搜索函数统一从根入口导入，不依赖 DOM、Vue 或 Tauri。

```ts
import { DEFAULT_SETTINGS, searchApps } from "@sol/core";
import type { AppEntry, SolSettings } from "@sol/core";
```

使用 `vp pack` 构建无副作用 ESM 和类型声明，工作区消费者通过 package exports 读取实际产物。运行 `vp test` 验证搜索与设置行为。
