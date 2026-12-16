import { ref } from "vue";

export type PackageManager = "vp" | "pnpm" | "npm" | "yarn" | "bun";

export interface PackageManagerOption {
  id: PackageManager;
  label: string;
}

export const PACKAGE_MANAGERS: PackageManagerOption[] = [
  { id: "vp", label: "vp" },
  { id: "pnpm", label: "pnpm" },
  { id: "npm", label: "npm" },
  { id: "yarn", label: "yarn" },
  { id: "bun", label: "bun" },
];

/** 同一会话内共用，切换工程后保持用户上次的选择。 */
export const packageManager = ref<PackageManager>("vp");

/** 只读安装命令；模板依赖已内嵌在 vendor 目录。 */
export function installCommand(manager: PackageManager): string {
  return `${manager} install`;
}

/** 运行 package.json 脚本：与各包管理器自身的写法保持一致。 */
export function runCommand(manager: PackageManager, script: string): string {
  return manager === "vp" || manager === "npm" || manager === "bun"
    ? `${manager} run ${script}`
    : `${manager} ${script}`;
}
