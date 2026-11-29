import { spawnSync } from "node:child_process";
import process from "node:process";

const ref = process.argv[2];
if (process.argv.length !== 3 || !/^[a-z0-9]{20}$/.test(ref)) {
  console.error("用法：node server/deploy.mjs <20 位 Supabase project ref>");
  process.exit(2);
}

const target = `--remote=${ref}`;
for (const args of [
  ["db", "push", target, "--skip-vault"],
  ["functions", "deploy", "publish-package", target, "--use-api"],
]) {
  const { status, error } = spawnSync("supabase", args, {
    cwd: import.meta.dirname,
    stdio: "inherit",
  });
  if (error) console.error(`无法运行 Supabase CLI：${error.message}`);
  if (status !== 0) process.exit(status ?? 1);
}
console.log(`已部署账号同步数据库和 publish-package：${ref}`);
