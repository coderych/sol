## 插件与内置指令图标

- 「关于 Sol」复用软件图标，Windows 系统设置指令使用系统原生设置图标。以下选图和处理规则适用于其余图标。
- 优先保留原图独特的轮廓、配色和质感，避免统一底板和白色符号。不同图标可以有不同主色，单枚图标用色克制，避免大面积粉色、鲜红色、复杂纹理和抽象图案。并排检查 24px 下能否快速区分功能。
- 同一插件的不同用户指令使用不同图标。主指令可沿用插件图标，其他指令在清单中单独指定 `icon`。
- 新增或替换插件、内置指令图标时，统一从 [Icon Museum 图墙](https://icon.museum/wall) 按功能选取素材，记录来源并确认使用许可。
- 使用前将素材处理为 256 × 256 的透明 PNG，圆角半径为边长的 23%，四角必须透明。插件图标放在插件清单指定的路径，内置指令图标按去掉 `sol:` 前缀的指令 ID 命名，放在 `apps/desktop/src/assets/commands/` 目录。
- 不能只依赖 CSS 裁切。检查浅色、深色背景，并确认独立窗口和任务栏使用的图标文件保留透明圆角。

## 编码与数据库演进原则

- 始终按第一版（v1）从零设计的标准编写与重构代码，不要写历史兼容代码、旧格式迁移分支、无意义的兜底回退或冗余包装层。
- 数据库与本地存储结构变更时，直接合并维护为单一完整定义（如单份完整初始化 SQL），不堆叠增量补丁脚本。
- 若遇到旧数据或旧缓存引发的异常，直接清理重置相关旧数据/缓存即可，不要为此在业务代码中增加兼容处理。

<!--VITE PLUS START-->

# Using Vite+, the Unified Toolchain for the Web

This project is using Vite+, a unified toolchain built on top of Vite, Rolldown, Vitest, tsdown, Oxlint, Oxfmt, and Vite Task. Vite+ wraps runtime management, package management, and frontend tooling in a single global CLI called `vp`. Vite+ is distinct from Vite, and it invokes Vite through `vp dev` and `vp build`. Run `vp help` to print a list of commands and `vp <command> --help` for information about a specific command.

Docs are local at `node_modules/vite-plus/docs` or online at https://viteplus.dev/guide/.

## Built-in Commands vs Scripts

`vp <name>` runs a built-in command. `vp run <name>` runs a `package.json` script or a `vite.config.ts` task. Scripts cannot overwrite built-ins, so `vp dev` and `vp run dev` may do different things. Check `package.json` and `vite.config.ts` first, and run `vp run <name>` when the project defines a script or task with that name.

## Tool Versions

Run `vp toolchain` to show versions and relationships in the active Vite+
release. Add a tool name to select part of the graph. For example, run
`vp toolchain vite`. Use `--global` to ignore the local `vite-plus` package. Use
`vp why <package>` to show the package-manager dependency graph.

## Review Checklist

- [ ] Run `vp install` after pulling remote changes and before getting started.
- [ ] Run `vp check` and `vp test` to format, lint, type check and test changes.
- [ ] Check if there are `vite.config.ts` tasks or `package.json` scripts necessary for validation, run via `vp run <script>`.
- [ ] If setup, runtime, or package-manager behavior looks wrong, run `vp env doctor` and include its output when asking for help.

<!--VITE PLUS END-->
