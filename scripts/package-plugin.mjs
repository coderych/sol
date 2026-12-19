import { spawnSync } from "node:child_process";
import { stat } from "node:fs/promises";
import { isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  ensureDeveloperTemplates,
  officialPlugins,
  packagePlugin,
  writeOfficialIndex,
} from "./lib/plugin-package.mjs";

const workspace = fileURLToPath(new URL("../", import.meta.url));
const pluginsRoot = join(workspace, "plugins");

async function resolveDirectory(argument) {
  const normalized = argument.replace(/\\/g, "/").replace(/\/+$/, "");
  const candidate = normalized.includes("/")
    ? resolve(workspace, normalized)
    : join(pluginsRoot, normalized);
  const name = relative(pluginsRoot, candidate).replace(/\\/g, "/");
  if (!name || name.startsWith("..") || isAbsolute(name))
    throw new Error(`插件必须位于 plugins/ 目录下：${argument}`);
  try {
    await stat(join(candidate, "sol.plugin.json"));
  } catch {
    throw new Error(`插件目录不存在或缺少 sol.plugin.json：${argument}`);
  }
  return name;
}

async function main() {
  const arguments_ = process.argv.slice(2).filter((argument) => argument !== "--");
  const directories =
    arguments_.length === 0
      ? [...officialPlugins]
      : [...new Set(await Promise.all(arguments_.map(resolveDirectory)))];

  const isPartial = arguments_.length > 0;
  const filters = [
    "--filter",
    "./packages/core",
    "--filter",
    "./packages/sdk",
    ...directories.flatMap((directory) => ["--filter", `./plugins/${directory}`]),
  ];
  const vp = join(workspace, "node_modules/vite-plus/bin/vp");
  try {
    await stat(vp);
  } catch {
    throw new Error("未找到 vite-plus，请先运行 vp install");
  }
  const build = spawnSync(process.execPath, [vp, "run", "--no-cache", ...filters, "build"], {
    cwd: workspace,
    stdio: "inherit",
  });
  if (build.error) throw build.error;
  if (build.status !== 0) {
    process.exitCode = build.status ?? 1;
    console.error("插件构建失败，未生成打包产物");
    return;
  }

  if (directories.includes("developer-tools")) {
    await ensureDeveloperTemplates(pluginsRoot);
  }

  for (const directory of directories) {
    const { manifest, file } = await packagePlugin(pluginsRoot, directory);
    console.log(`Packaged ${manifest.id} ${manifest.version} -> ${relative(workspace, file)}`);
  }

  if (directories.some((directory) => officialPlugins.includes(directory))) {
    await writeOfficialIndex(pluginsRoot, { preserveMissing: isPartial });
    console.log("Updated plugins/index.json");
  }
}

try {
  await main();
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
}
