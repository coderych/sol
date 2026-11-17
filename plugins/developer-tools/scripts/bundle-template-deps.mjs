import { readFile, readdir, mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

// 使用各公共包的实际发布入口，工程不依赖 Sol 工作区路径或未发布的 registry 包。
const workspace = fileURLToPath(new URL("../../../", import.meta.url));
const catalog = Object.fromEntries(
  (await readFile(join(workspace, "pnpm-workspace.yaml"), "utf8"))
    .replaceAll("\r", "")
    .split("catalog:\n")[1]
    .split("\noverrides:")[0]
    .split("\n")
    .flatMap((line) => {
      const match = line.match(/^  (?<name>"[^"]+"|[^: ]+): (?<version>.+)$/);
      return match ? [[match.groups.name.replaceAll('"', ""), match.groups.version.trim()]] : [];
    }),
);
const files = {};
async function collect(source, target) {
  for (const entry of await readdir(source, { withFileTypes: true })) {
    if (entry.name === "__tests__" || entry.name.endsWith(".map")) continue;
    const relative = `${target}/${entry.name}`;
    if (entry.isDirectory()) await collect(join(source, entry.name), relative);
    else if (entry.isFile()) files[relative] = await readFile(join(source, entry.name), "utf8");
    else throw new Error(`Template dependency contains a link: ${relative}`);
  }
}
for (const name of ["sdk", "core", "ui"]) {
  const source = join(workspace, "packages", name);
  const metadata = JSON.parse(await readFile(join(source, "package.json"), "utf8"));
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
    throw new Error("Unresolved template dependency");
  files[`vendor/${name}/package.json`] = JSON.stringify(
    {
      name: metadata.name,
      version: metadata.version,
      type: "module",
      exports: metadata.exports,
      dependencies,
    },
    null,
    2,
  );
  await collect(
    join(source, name === "ui" ? "src" : "dist"),
    `vendor/${name}/${name === "ui" ? "src" : "dist"}`,
  );
}
const output = fileURLToPath(new URL("../dist/template-deps.json", import.meta.url));
await mkdir(fileURLToPath(new URL("../dist/", import.meta.url)), { recursive: true });
await writeFile(output, JSON.stringify(files));
