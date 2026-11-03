# shadcn-vue

基于 Vue / Reka UI 的组件源码生成工具。Sol 只在 packages/ui 生成基础组件，通过 @sol/ui 导入；业务 Header 和页面逻辑留在宿主。

## 初始化与生成组件

Source: [CLI](https://www.shadcn-vue.com/docs/cli)

官方 CLI 的 init 会初始化配置、类名工具和 CSS 变量，add 会按 registry 条目生成组件源码及其依赖。它提供的是可维护源码，需要更新生成文件时先审查覆盖范围；不是安装一个黑盒组件库后只升级包版本。

先用 vp create 的受支持 Vue + TypeScript 模板生成 UI 包，并接入 [Tailwind](./tailwind.md)。在 packages/ui 用 vp 补齐缺少的构建依赖，再通过 npx 执行生成器：

```bash
vp add tailwindcss
vp add -D @tailwindcss/vite @types/node
npx shadcn-vue@latest init
npx shadcn-vue@latest add button input scroll-area separator
npx shadcn-vue@latest add label switch select dropdown-menu dialog
vp install
```

记录首次实际 CLI 版本，后续将 @latest 替换为该版本；可用 init/add 的 --cwd 指定目录，覆盖已有组件需审查 --overwrite。显式增补依赖和安装锁文件均使用 vp，不使用 pnpm dlx 启动 shadcn-vue，也不另行生成 npm 锁文件。

npx 只改变 CLI 的启动方式，init/add 本身仍可能按项目包管理器自动安装 registry 依赖；不能因此假定内部安装器已切换。自动安装失败时，按 registry 声明通过 vp 补齐依赖再重试生成，不虚构跳过安装参数，也不手写组件绕过。

**components.json、类名工具、基础主题和组件必须由 init/add 生成，禁止手动创建、复制源码或脚本拼装替代。**识别失败先检查模板/目录/CLI 参数，仍失败记录阻塞；生成成功后才调整样式与配置。

## 设置组件生成路径

Source: [components.json](https://www.shadcn-vue.com/docs/components-json)

components.json 告诉 CLI 去哪里生成文件、如何写导入；CLI 同时读取 tsconfig 的 paths 来解析目标目录。它不代替 Vite 的运行时别名或包的 exports。Tailwind v4 的 config 留空，css 指向真实样式入口，cssVariables 决定是否使用变量主题。

以下字段合入 CLI 已生成的 components.json，保留其 style/preset 等字段；初始化选定的风格和基础色不作为日常主题切换开关。Sol 示例组件统一放 src/components：

```json
{
  "typescript": true,
  "tailwind": {
    "config": "",
    "css": "src/styles/index.css",
    "baseColor": "neutral",
    "cssVariables": true
  },
  "aliases": {
    "components": "@sol/ui/components",
    "ui": "@sol/ui/components",
    "lib": "@sol/ui/lib",
    "utils": "@sol/ui/lib/utils",
    "composables": "@sol/ui/composables"
  }
}
```

UI 包已有根 tsconfig 的路径解析同步调整；模板拆分了 tsconfig.app.json 时，将对应路径配置同步到应用配置或共同继承的配置中：

```json
{
  "compilerOptions": {
    "paths": { "@sol/ui/*": ["./src/*"] }
  }
}
```

上述 aliases 与 tsconfig paths 仅用于 CLI 定位生成目录。每次 init/add 后，将生成源码中指向 UI 包内部的 `@sol/ui/*` 导入改为相对当前文件的路径，组件、工具、composables 及其重导出都要检查；保留生成组件的行为与样式。例如在 `src/components/button/Button.vue` 中：

```ts
import { cn } from "../../lib/utils";
```

共享源码由消费应用的 Vite 编译，UI 包自己的 Vite/tsconfig 别名不会随源码生效，因此不能依赖它们解析内部导入。后续 add 重新生成的导入也按同一规则调整。

## 从共享包导入

Source: [Vite Installation](https://www.shadcn-vue.com/docs/installation/vite)

官方 Vite 接入要求 Vue 编译插件、Tailwind 样式和 TypeScript/Vite 别名一致。Sol 在此基础上把生成源码放到共享 UI 包：向 UI 包已生成的 package.json 合入项目导出，依赖与脚本保留；以下 exports 是 Sol 的工作区约定：

```json
{
  "name": "@sol/ui",
  "exports": {
    ".": "./src/index.ts",
    "./styles.css": "./src/styles/index.css"
  }
}
```

在 `src/index.ts` 汇总具名组件导出，确认公开入口实际存在；组件、工具和 composables 的子路径别名仅供 CLI 定位目录，生成源码按上节改用相对导入，不作为公共 exports。消费者在 apps/desktop 安装工作区依赖，由 Vue 插件编译共享 SFC：

```bash
vp add @sol/ui@workspace:*
```

```ts
import { Button } from "@sol/ui";
import { ScrollArea } from "@sol/ui";
```

## 固定 Header 与滚动内容

Source: [Scroll Area](https://www.shadcn-vue.com/docs/components/scroll-area)

ScrollArea 为原生滚动提供自定义轨道，示例使用明确的可用高度，并将内容 padding 放在内部。用于 flex 布局时，祖先必须允许子区域收缩；在已导入 ScrollArea 的业务组件中使用，控件本身仍由 npx 执行 add 生成：

```vue
<template>
  <section class="flex h-full min-h-0 flex-col overflow-hidden">
    <header class="h-12 shrink-0 border-b-[1px] px-4">
      <slot name="header" />
    </header>
    <ScrollArea class="min-h-0 flex-1">
      <div class="p-4"><slot /></div>
    </ScrollArea>
  </section>
</template>
```

padding 放 viewport 内的内容层，避免轨道内缩；检查生成组件是否已包含 ScrollBar，不能重复添加。按 [UI 规范](../03-UI-UX设计规范.md)调整生成样式，移除 shadow/outline/ring，保留可见的边框/背景焦点；保留 Reka 的键盘和 ARIA 行为。
