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
