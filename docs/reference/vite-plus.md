# Vite+

前端开发、构建、检查和工作区任务工具。Sol 使用生成器建立工程，配置片段仅用于调整已生成文件。

## 安装 vp

Source: [Global CLI](https://viteplus.dev/guide/global-cli)

Windows PowerShell：

```powershell
irm https://vite.plus/ps1 | iex
```

macOS / Linux：

```bash
curl -fsSL https://vite.plus | bash
```

全局 vp 是管理运行环境、包管理器和任务的独立入口，不要求先安装 Node。项目里的 vite-plus 则用于固定本地工具链；两者作用不同。安装后新开终端运行 `vp help`；已有 vp 时先检查，不重复安装。

## 生成工作区与包

Source: [Creating a Project](https://viteplus.dev/guide/create)

```bash
vp create --list
vp create
```

create 支持生成新工作区、应用和库，也能向已有工作区添加包；内置模板可使用 --directory，社区模板参数应以该模板实际支持项为准。Sol 选择工作区和 Vue + TypeScript 模板，应用放 apps/desktop，库放 packages；生成器拒绝非空目录时，在支持的新目录生成后整体迁移真实输出，保留原有文件。

已有工作区中新增 core 库，命令从根目录执行，目标目录尚不存在：

```bash
vp create vite:library --directory packages/core
```

UI 包选择当前生成器支持的 Vue 模板。**禁止手动创建 package.json、tsconfig、Vite 配置或工作区声明代替生成器；shadcn-vue 配置和组件必须由 init/add 生成。**生成失败先修复环境/模板，不能手写补齐。

## 固定运行环境

Source: [Environment](https://viteplus.dev/guide/env)

工作区根目录示例；实际版本以所选依赖要求与解析结果为准：

```bash
vp env pin node@24 pnpm@10
vp env current
vp toolchain
```

env 属于全局 CLI，Node 与包管理器可以独立选择；更换 Node 不会自动改用另一种包管理器。提交生成的环境声明、packageManager 和锁文件。Vite core / Vitest 覆盖沿用生成器结果，升级时核对同一套工具链。

## 安装与添加依赖

Source: [Package Management](https://viteplus.dev/guide/package-management)

vp 根据工作区的 packageManager 等声明及锁文件选择底层包管理器；统一命令入口不代表切换锁文件格式。项目中显式安装依赖一律使用 vp，在真实工作区和包目录建立后执行：

```bash
vp install
vp -C apps/desktop add vue
vp -C apps/desktop add -D typescript vue-tsc @vue/tsconfig @types/node
```

已有锁文件的 CI 使用 `vp install --frozen-lockfile`；-D 表示开发依赖，依赖写入实际使用它的包。shadcn-vue 生成器单独使用 npx 启动，见 [shadcn-vue](./shadcn-vue.md)，不通过 npx 安装项目依赖。

## 配置 Vue 开发服务

Source: [Tauri Vite Setup](https://v2.tauri.app/start/frontend/vite/)

向 apps/desktop 已生成的 Vite 配置合并以下字段；保留其余必要配置，Tailwind 插件另见 [Tailwind](./tailwind.md)。

```ts
import { fileURLToPath, URL } from "node:url";
import { defineConfig } from "vite-plus";
import vue from "@vitejs/plugin-vue";

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: { outDir: "dist" },
});
```

Tauri devUrl 必须与 host/port 一致；端口占用时失败，不能悄悄切换。

## 开发、检查与构建

Source: [Run](https://viteplus.dev/guide/run)、[Pack](https://viteplus.dev/guide/pack)

```bash
vp -C apps/desktop dev
vp -C apps/desktop run typecheck
vp -C apps/desktop build
vp -C packages/core pack
```

内置 dev/build/test/pack 等命令不会被同名脚本覆盖，调用项目脚本必须用 vp run。pack 基于 tsdown 构建库，可生成声明和不同格式，配置放 Vite 配置的 pack 字段；HTML 应用用 build。typecheck 脚本须已在生成的 package.json 中配置，Vue 使用 vue-tsc。桌面启动、包导出与跨包配置见 [07](../07-技术栈使用指南.md)。
