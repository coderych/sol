import { readFile, readdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { parse as parseYaml } from "yaml";

const templateRoot = dirname(fileURLToPath(import.meta.url));
const pluginRoot = join(templateRoot, "..");
const workspace = join(pluginRoot, "..", "..");
const sourceRoot = join(pluginRoot, "templates");
const sharedOutput = join(pluginRoot, "..", "dev-templates.json");

const frameworks = ["vue", "react", "vanilla"];
const languages = ["ts", "js"];

const workspaceConfig = parseYaml(await readFile(join(workspace, "pnpm-workspace.yaml"), "utf8"));
const catalog = workspaceConfig?.catalog ?? {};

function catalogVersion(name) {
  const version = catalog[name];
  if (!version) throw new Error(`pnpm-workspace.yaml catalog 缺少依赖：${name}`);
  return version;
}

async function readTree(directory, prefix = "") {
  const files = {};
  const entries = await readdir(directory, { withFileTypes: true });
  entries.sort((left, right) => left.name.localeCompare(right.name));
  for (const entry of entries) {
    const path = join(directory, entry.name);
    const name = `${prefix}${entry.name}`;
    if (entry.isDirectory()) Object.assign(files, await readTree(path, `${name}/`));
    else if (entry.isFile()) {
      // 模板文件统一使用 .tpl 后缀，输出工程时还原真实文件名。
      const target = name.replace(/\.tpl$/, "");
      files[target] = await readFile(path, "utf8");
    } else throw new Error(`模板包含链接：${name}`);
  }
  return files;
}

async function collectVendor(name, source, target) {
  const metadata = JSON.parse(
    await readFile(join(workspace, "packages", name, "package.json"), "utf8"),
  );
  const dependencies = Object.fromEntries(
    Object.entries(metadata.dependencies ?? {}).map(([key, version]) => [
      key,
      key.startsWith("@sol/")
        ? `file:../${key.slice(5)}`
        : version === "catalog:"
          ? catalog[key]
          : version,
    ]),
  );
  if (Object.values(dependencies).some((version) => !version))
    throw new Error("模板依赖版本未解析");
  const files = {
    [`vendor/${name}/package.json`]: JSON.stringify(
      {
        name: metadata.name,
        version: metadata.version,
        type: "module",
        exports: metadata.exports,
        dependencies,
      },
      null,
      2,
    ),
  };
  const tree = await readTree(source);
  for (const [path, content] of Object.entries(tree))
    files[`vendor/${name}/${target}/${path}`] = content;
  return files;
}

const icons = {};
for (const [name, content] of Object.entries(await readTree(join(sourceRoot, "icons"))))
  icons[name.replace(/\.tpl$/, "").replace(/\.svg$/, "")] = content;

const vendor = {
  base: {
    ...(await collectVendor("sdk", join(workspace, "packages", "sdk", "dist"), "dist")),
    ...(await collectVendor("core", join(workspace, "packages", "core", "dist"), "dist")),
  },
  ui: await collectVendor("ui", join(workspace, "packages", "ui", "src"), "src"),
};

const frameworkDependencies = {
  vue: { vue: "^3.5.42" },
  react: { react: "^19.2.0", "react-dom": "^19.2.0" },
  vanilla: {},
};

const frameworkDevDependencies = {
  vue: {
    "@tailwindcss/vite": catalogVersion("@tailwindcss/vite"),
    "@vitejs/plugin-vue": "^6.0.8",
    tailwindcss: catalogVersion("tailwindcss"),
  },
  react: { "@vitejs/plugin-react": "^5.1.1" },
  vanilla: {},
};

const typeDevDependencies = {
  vue: { "vue-tsc": "^3.3.11" },
  react: { "@types/react": "^19.2.0", "@types/react-dom": "^19.2.0" },
  vanilla: {},
};

const typecheckCommands = {
  vue: "vue-tsc --noEmit",
  react: "tsc --noEmit",
  vanilla: "tsc --noEmit",
};

const packBlock = (language) =>
  `  pack: {\n    entry: "src/commands/actions.${language}",\n    format: ["iife"],\n    globalName: "SolPlugin",\n    dts: false,\n    clean: false,\n    sourcemap: false,\n    deps: { alwaysBundle: ["@sol/sdk"] },\n    outputOptions: { entryFileNames: "actions.js" },\n  },`;

function mainEntry(framework, language) {
  if (framework === "vue" || framework === "vanilla") return `/src/main.${language}`;
  return `/src/main.${language === "ts" ? "tsx" : "jsx"}`;
}

function renameModule(name, language) {
  if (language === "ts") return name;
  if (name.endsWith(".tsx")) return name.replace(/\.tsx$/, ".jsx");
  if (name.endsWith(".ts")) return name.replace(/\.ts$/, ".js");
  return name;
}

function packageManifest(framework, kind, language, name) {
  const dependencies = {
    "@sol/core": "file:vendor/core",
    "@sol/sdk": "file:vendor/sdk",
    ...(framework === "vue" ? { "@sol/ui": "file:vendor/ui" } : {}),
    ...frameworkDependencies[framework],
  };
  const devDependencies = {
    "vite-plus": catalogVersion("vite-plus"),
    vite: catalogVersion("vite"),
    ...frameworkDevDependencies[framework],
    ...(language === "ts" ? { typescript: "~6.0.0", ...typeDevDependencies[framework] } : {}),
  };
  const scripts =
    kind === "script"
      ? {
          dev: "vp pack --watch",
          build: "vp pack",
          ...(language === "ts" ? { typecheck: typecheckCommands.vanilla } : {}),
        }
      : {
          dev: "vp dev",
          build: kind === "mixed" ? "vp build && vp pack" : "vp build",
          ...(language === "ts"
            ? { typecheck: typecheckCommands[framework === "vanilla" ? "vanilla" : framework] }
            : {}),
        };
  return JSON.stringify(
    {
      name: name || "__PLUGIN_ID__",
      version: "0.1.0",
      private: true,
      type: "module",
      scripts,
      dependencies,
      devDependencies,
      devEngines: {
        packageManager: { name: "pnpm", version: "12.15.0", onFail: "download" },
      },
      engines: { node: ">=22.18.0" },
    },
    null,
    2,
  );
}

function readme(framework, kind, language) {
  const frameworkName =
    framework === "vanilla" ? "原生 Web" : framework[0].toUpperCase() + framework.slice(1);
  const kindName = kind === "script" ? "脚本插件" : kind === "mixed" ? "混合插件" : "界面插件";
  const devStep =
    kind === "script"
      ? `监听脚本构建：\n\n\`\`\`bash\nvp run dev\n\`\`\`\n\n在「开发者工具」中启动预览后，可从启动器运行「复制输入」。修改后运行 \`vp run build\` 重新构建，再在开发者工具中点击「重新载入」。`
      : `启动开发服务器（HMR）：\n\n\`\`\`bash\nvp run dev\n\`\`\`\n\n在「开发者工具」中点击「启动预览」，填写开发服务器地址（默认 http://localhost:5173），即可在启动器中打开并热更新界面。`;
  return `# __PLUGIN_NAME__

Sol ${kindName}工程，使用 ${frameworkName} + ${language === "ts" ? "TypeScript" : "JavaScript"}。

## 开始

在工程目录执行：

\`\`\`bash
vp install
\`\`\`

${devStep}

## 构建

\`\`\`bash
vp run build
\`\`\`

## 目录结构

\`\`\`text
├─ sol.plugin.json        清单：指令、权限、配置 schema（icon 指向 public/ 内文件）
├─ public/                静态资源（Vite 约定）：图标等，构建时原样拷贝进 dist/
├─ index.html             页面入口（所有 ui 指令共享这一个入口）
├─ src/                   源码
└─ vite.config.ts         构建配置
\`\`\`

## 更多

- 清单文件：sol.plugin.json
- SDK 文档：Sol 插件系统与 SDK 文档
- 依赖已经内嵌在 vendor 目录，无需从 npm 安装 @sol/sdk。
- 多个 ui 指令共享同一入口：在 app 里用 \`sol.lifecycle.onEnter\` 拿到 \`ctx.commandCode\`，按指令用 \`v-if\` 切换视图组件，不要为每类指令另建 HTML 入口与 app 实例；\`settingsEntry\`、overlay 等宿主约定专用页面才使用独立入口。
`;
}

const template = {};
const sharedStyle = await readFile(join(sourceRoot, "shared", "style.css.tpl"), "utf8");
const scriptSource = (await readTree(join(sourceRoot, "script", "src")))["commands/actions.ts"];

async function buildCombo(framework, kind, language) {
  const files = {};
  const isScript = kind === "script";
  const pack = kind === "ui" ? "" : `${packBlock(language)}\n`;

  if (isScript) {
    files[renameModule("src/commands/actions.ts", language)] = scriptSource;
    files["vite.config.ts"] = (
      await readFile(join(sourceRoot, "script", "vite.config.ts.tpl"), "utf8")
    ).replaceAll("__ENTRY__", `actions.${language}`);
    if (language === "ts")
      files["tsconfig.json"] = await readFile(
        join(sourceRoot, "script", "tsconfig.json.tpl"),
        "utf8",
      );
  } else {
    const tree = await readTree(join(sourceRoot, framework));
    for (const [path, content] of Object.entries(tree)) {
      if (language === "js" && path === "tsconfig.json") continue;
      const name = renameModule(path, language);
      const text = content
        .replace(/^[ \t]*__PACK__,[ \t]*\r?\n/m, pack)
        .replaceAll("__ENTRY__", mainEntry(framework, language))
        .replaceAll("__MAIN_FILE__", `src/main.${language}`)
        .replaceAll("__APP_FILE__", `src/App.${language === "ts" ? "tsx" : "jsx"}`)
        .replaceAll("__SCRIPT_ATTR__", language === "ts" ? ' lang="ts"' : "");
      files[name] = text;
    }
    if (framework !== "vue") files["src/style.css"] = sharedStyle;
    if (kind === "mixed") files[renameModule("src/commands/actions.ts", language)] = scriptSource;
  }

  files["package.json"] = packageManifest(framework, kind, language, "__PLUGIN_ID__");
  files["pnpm-workspace.yaml"] =
    `packages:\n  - vendor/*\noverrides:\n  vite: ${catalogVersion("vite")}\npeerDependencyRules:\n  allowAny:\n    - vite\n`;
  files[".gitignore"] = "node_modules/\ndist/\n.env*\n*.log\n";
  files["README.md"] = readme(framework, kind, language);
  for (const [name, content] of Object.entries(files)) {
    if (/__(PACK|ENTRY|SCRIPT_ATTR|MAIN_FILE|APP_FILE)__/.test(content))
      throw new Error(`模板占位符未替换：${framework}|${kind}|${language} ${name}`);
  }
  return { files };
}

for (const framework of [...frameworks, "base"]) {
  for (const language of languages) {
    for (const kind of ["ui", "script", "mixed"]) {
      if (framework === "base" && kind !== "script") continue;
      if (framework !== "base" && kind === "script") continue;
      template[`${framework}|${kind}|${language}`] = await buildCombo(framework, kind, language);
    }
  }
}

const result = { icons, vendor, projects: template };
const json = JSON.stringify(result);
if (json.length > 64 * 1024 * 1024) throw new Error("开发模板超过大小上限");
await writeFile(sharedOutput, json);
console.log(
  `Generated ${Object.keys(template).length} project templates (${(json.length / 1024 / 1024).toFixed(1)} MiB)`,
);
