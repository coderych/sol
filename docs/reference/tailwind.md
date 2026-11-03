# Tailwind CSS 4

通过 Vite 插件处理工具类，共享 CSS 变量表达主题。使用已生成的工程与样式文件；shadcn 基础主题必须由 init 生成，再按 Sol 规范增量调整。

## 安装 Vite 插件

Source: [Using Vite](https://tailwindcss.com/docs/installation/using-vite)

官方 Vite 路线安装 tailwindcss 与 @tailwindcss/vite，将插件加入 Vite，再由 CSS 入口导入 Tailwind。Sol 统一通过 vp 安装；在 apps/desktop 执行，并向已有 plugins 添加插件，保留 Vue 等现有插件：

```bash
vp add -D tailwindcss @tailwindcss/vite
```

```ts
import { defineConfig } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({ plugins: [vue(), tailwindcss()] });
```

UI 包若处理自己的 CSS，也声明所需依赖。v4 不再使用 v3 的 init -p 流程。

## 加载共享样式与扫描源码

Source: [Detecting Classes](https://tailwindcss.com/docs/detecting-classes-in-source-files)

Tailwind 按纯文本扫描完整类名，不执行 JavaScript 字符串拼接；工作区共享组件等未被自动检测的来源用 @source 显式声明。Sol 的 UI 生成样式保留 `@import "tailwindcss";` 与完整主题，导出为 @sol/ui/styles.css；desktop 的已有样式入口调整为：

```css
/* apps/desktop/src/styles/index.css */
@import "@sol/ui/styles.css";
@source "..";
@source "../../../../packages/ui/src";
```

路径相对当前 CSS 文件；从 main.ts 导入该入口。使用安装包里的 UI 时改为真实安装路径。类名用完整字符串，不能运行期拼接 `bg-${color}-500`；动态颜色用 CSS 变量。

## 配置主题变量

Source: [Theme](https://tailwindcss.com/docs/theme)、[Dark Mode](https://tailwindcss.com/docs/dark-mode)

@theme 声明会参与工具类生成的设计变量；引用另一个 CSS 变量时使用 inline，让工具类直接引用目标值。dark 默认跟随系统媒体查询，改为手动切换时用 @custom-variant 指定选择器。向 shadcn-vue init 已生成的 UI 样式合入片段，保留其他语义变量和映射：

```css
:root {
  --sol-focus: oklch(0.48 0.12 255);
}
.dark {
  --sol-focus: oklch(0.76 0.1 255);
}
@custom-variant dark (&:where(.dark, .dark *));
@theme inline {
  --color-sol-focus: var(--sol-focus);
}
```

每个 WebView 独立应用宿主下发的有效主题；根元素切换 .dark，不能依赖另一个 document 的 class。生成样式已有 dark 变体时直接调整该声明，不能重复维护两套。

## 按 Sol 规范表达焦点与边界

Source: [UI 规范](../03-UI-UX设计规范.md)

控件使用 1px 边框，focus-visible 改变现有边框颜色和背景；修改生成组件的所有状态类，移除 shadow/outline/ring 后仍须保证焦点可见。ScrollArea 外层不放 padding，Header 固定、祖先保留 min-h-0。CSS blur 与原生桌面材质分别验证。
