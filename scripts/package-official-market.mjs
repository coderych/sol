import { fileURLToPath } from "node:url";
import { join } from "node:path";
import {
  officialPlugins,
  packagePlugin,
  syncTemplateDeps,
  writeOfficialIndex,
} from "./lib/plugin-package.mjs";

const workspace = fileURLToPath(new URL("../", import.meta.url));
const pluginsRoot = join(workspace, "plugins");

for (const directory of officialPlugins) await packagePlugin(pluginsRoot, directory);
await writeOfficialIndex(pluginsRoot);
await syncTemplateDeps(pluginsRoot);
console.log(`Packaged ${officialPlugins.length} official plugins into release directories`);
