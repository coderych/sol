import { readFile, readdir, mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { createHash } from "node:crypto";
import { zipSync } from "fflate";

const root = fileURLToPath(new URL("../", import.meta.url));
const files = {};
async function collect(directory, prefix) {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    if (entry.isDirectory()) await collect(join(directory, entry.name), `${prefix}${entry.name}/`);
    else if (entry.isFile())
      files[prefix + entry.name] = new Uint8Array(await readFile(join(directory, entry.name)));
    else throw new Error("Demo package must contain only regular files");
  }
}
await collect(join(root, "dist"), "dist/");
await collect(join(root, "assets"), "assets/");
const manifest = JSON.parse(await readFile(join(root, "sol.plugin.json"), "utf8"));
manifest.id = "com.example.sdk-demo";
manifest.permissions = manifest.permissions.filter(
  (permission) => permission !== "developer:manage",
);
manifest.scopes.commands = manifest.scopes.commands.map((id) =>
  id.replace("com.sol.sdk-demo:", "com.example.sdk-demo:"),
);
files["sol.plugin.json"] = new TextEncoder().encode(JSON.stringify(manifest, null, 2) + "\n");
const archive = zipSync(files, { level: 6 });
const directory = join(root, "artifacts");
await mkdir(directory, { recursive: true });
const name = `sdk-demo-${manifest.version}.zip`;
await writeFile(join(directory, name), archive);
await writeFile(
  join(directory, `${name}.sha256`),
  createHash("sha256").update(archive).digest("hex") + `  ${name}\n`,
);
console.log(`Packaged ${name} (${archive.byteLength} bytes)`);
