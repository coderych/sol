import { mkdir, readFile, readdir, stat, writeFile } from "node:fs/promises";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { zipSync } from "fflate";

export const officialPlugins = [
  "developer-tools",
  "sdk-demo",
  "ip",
  "clipboard",
  "search",
  "kill",
  "translate",
  "web-launcher",
  "snippets",
  "dev-utils",
  "json-editor",
  "calc-pad",
  "projects",
  "markdown-editor",
];

export async function ensureDeveloperTemplates(pluginsRoot) {
  const output = join(pluginsRoot, "dev-templates.json");
  const generator = join(pluginsRoot, "developer-tools", "scripts", "bundle-templates.mjs");
  const result = spawnSync(process.execPath, [generator], {
    cwd: join(pluginsRoot, "developer-tools"),
    stdio: "inherit",
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    // 构建环境可能尚未编译 SDK/Core；已有产物时沿用，避免阻断市场打包。
    await stat(output).catch(() => {
      throw new Error("生成 dev-templates.json 失败");
    });
  }
  return output;
}

async function collect(directory, prefix, files) {
  const entries = await readdir(directory, { withFileTypes: true });
  entries.sort((left, right) => left.name.localeCompare(right.name));
  for (const entry of entries) {
    const path = `${prefix}${entry.name}`;
    if (entry.isDirectory()) await collect(join(directory, entry.name), `${path}/`, files);
    else if (entry.isFile())
      files[path] = new Uint8Array(await readFile(join(directory, entry.name)));
    else throw new Error(`官方插件包不允许链接：${path}`);
  }
}

export async function readManifest(pluginsRoot, directory) {
  return JSON.parse(await readFile(join(pluginsRoot, directory, "sol.plugin.json"), "utf8"));
}

export async function packagePlugin(pluginsRoot, directory) {
  const root = join(pluginsRoot, directory);
  const manifest = await readManifest(pluginsRoot, directory);
  const files = {};
  await collect(join(root, "dist"), "dist/", files);
  // 静态资源目录与 Vite 约定对齐：public/ 内文件原样进入安装包，manifest.icon 相对包根解析。
  await collect(join(root, "public"), "public/", files);
  files["sol.plugin.json"] = new Uint8Array(await readFile(join(root, "sol.plugin.json")));
  const archive = zipSync(files, { level: 6 });
  await mkdir(join(root, "releases"), { recursive: true });
  const file = join(root, "releases", `${manifest.version}.zip`);
  await writeFile(file, archive);
  return { manifest, file };
}

export async function writeOfficialIndex(pluginsRoot) {
  const indexPath = join(pluginsRoot, "index.json");
  // 保留既有上架时间，避免每次打包把“可安装”排序刷新成构建顺序。
  const previousPublished = new Map();
  try {
    const previous = JSON.parse(await readFile(indexPath, "utf8"));
    for (const entry of previous.directories ?? []) {
      if (typeof entry.publishedAt === "number" && entry.publishedAt > 0)
        previousPublished.set(entry.id, entry.publishedAt);
    }
  } catch {
    // 首次生成或旧索引不可读时按清单修改时间初始化。
  }
  const directories = [];
  for (const directory of officialPlugins) {
    const releases = join(pluginsRoot, directory, "releases");
    let archives;
    try {
      archives = await readdir(releases);
    } catch {
      continue;
    }
    if (!archives.some((name) => name.endsWith(".zip"))) continue;
    const manifest = await readManifest(pluginsRoot, directory);
    const publishedAt =
      previousPublished.get(manifest.id) ??
      Math.round((await stat(join(pluginsRoot, directory, "sol.plugin.json"))).mtimeMs);
    directories.push({ id: manifest.id, path: `${directory}/releases`, publishedAt });
  }
  await writeFile(indexPath, JSON.stringify({ directories }, null, 2) + "\n");
}
