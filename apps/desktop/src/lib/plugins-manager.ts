import type { PluginSummary } from "@sol/core";

/**
 * 批量启用/停用只作用于运行时可控的正常插件：
 * 不兼容、加载失败与待卸载的行无法切换，选中会让整批操作在首行报错中断。
 */
export function bulkEnableTargets(
  plugins: readonly PluginSummary[],
  enabled: boolean,
): PluginSummary[] {
  return plugins.filter(
    (plugin) =>
      !plugin.uninstallPending &&
      !plugin.broken &&
      !plugin.incompatible &&
      plugin.enabled !== enabled,
  );
}

/** 已安装列表：最近运行优先，从未运行的按名称排在后面。 */
export function sortInstalledPlugins<T extends { name: string; lastUsedAt?: number | null }>(
  plugins: readonly T[],
): T[] {
  return [...plugins].sort((left, right) => {
    const byUsed = (right.lastUsedAt ?? 0) - (left.lastUsedAt ?? 0);
    return byUsed || left.name.localeCompare(right.name, "zh-CN");
  });
}

/** 可安装列表：最近上架优先；缺少上架时间的条目保持市场原始顺序。 */
export function sortMarketPlugins<T extends { publishedAt?: number | null }>(
  plugins: readonly T[],
): T[] {
  return [...plugins].sort((left, right) => (right.publishedAt ?? 0) - (left.publishedAt ?? 0));
}

const HIGH_RISK_PERMISSIONS = new Set(["process:exec", "developer:manage"]);

/** 判定是否属于必须在授权页明显区分并由用户手动勾选的高危权限。 */
export function isHighRiskPermission(permission: string): boolean {
  return HIGH_RISK_PERMISSIONS.has(permission);
}

/** 将权限列表拆分为普通权限与高危权限。 */
export function splitPermissions(permissions: readonly string[]): {
  standard: string[];
  highRisk: string[];
} {
  const standard: string[] = [];
  const highRisk: string[] = [];
  for (const permission of permissions) {
    if (isHighRiskPermission(permission)) {
      highRisk.push(permission);
    } else {
      standard.push(permission);
    }
  }
  return { standard, highRisk };
}

/**
 * 一键授权时仅自动勾选普通权限，高危权限必须由用户手动勾选（保留用户已手动勾选的项）。
 */
export function approveStandardPermissions(
  permissions: readonly string[],
  currentApproved: readonly string[],
): string[] {
  const next = new Set(currentApproved);
  for (const permission of permissions) {
    if (!isHighRiskPermission(permission)) {
      next.add(permission);
    }
  }
  return permissions.filter((permission) => next.has(permission));
}
