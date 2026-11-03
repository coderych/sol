# 关键技术参考

参考 [Context7](https://context7.com/) 的条目组织方式：每个主题先总结 Source 指向资源的关键行为、适用条件和限制，再给出 Sol 使用片段。只保留以下五项关键技术；官方机制与 Sol 的目录/样式约定分别说明，按实际工程版本选用。

| 技术                            | 主要主题                                   | 官方来源                                                         |
| ------------------------------- | ------------------------------------------ | ---------------------------------------------------------------- |
| [Vite+](./vite-plus.md)         | CLI 安装、生成工程、环境、开发与构建       | [Vite+](https://viteplus.dev/guide/create)                       |
| [Tauri 2](./tauri.md)           | 环境、初始化、窗口、Rust 调用、权限        | [Tauri](https://v2.tauri.app/)                                   |
| [Vue 3 / TypeScript](./vue.md)  | 模板类型检查、组件接口、异步状态、生命周期 | [Vue](https://vuejs.org/guide/introduction.html)                 |
| [shadcn-vue](./shadcn-vue.md)   | init/add、生成路径、共享导出、滚动布局     | [shadcn-vue](https://www.shadcn-vue.com/docs/cli)                |
| [Tailwind CSS 4](./tailwind.md) | Vite 集成、源码扫描、CSS 主题变量          | [Tailwind](https://tailwindcss.com/docs/installation/using-vite) |

**生成规则**：工程骨架必须由 vp create 生成，UI 配置/工具/基础主题/组件必须由 shadcn-vue init/add 生成；禁止手动创建、复制模板或脚本拼装替代。代码片段只用于调整真实生成结果；CLI 版本和依赖以项目记录、锁文件为准。

**命令约定**：shadcn-vue 统一用 `npx shadcn-vue@<版本> init/add` 启动；JavaScript 项目依赖统一用 `vp add`、`vp install`，项目脚本用 `vp run`。npx 用于执行生成器，不作为项目依赖安装入口；Rust crate 使用 Cargo。生成器内部的自动依赖安装行为见 [shadcn-vue](./shadcn-vue.md#初始化与生成组件)。

产品任务与交付顺序见 [08 路线图](../08-路线图与里程碑.md)，跨技术接入见 [07](../07-技术栈使用指南.md)。SDK 统一在 [04](../04-插件系统与SDK.md)，Schema/配置/SQLite/资产规则见 [05](../05-数据与同步.md)，原生服务接入见 [07 原生服务](../07-技术栈使用指南.md#33-原生服务与能力状态)。
