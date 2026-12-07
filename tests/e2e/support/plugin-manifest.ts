/**
 * 原生 e2e 手写清单的最小合法基线。
 * 契约只保留插件自身 version 与 engines.sol；旧版本字段已被硬切删除。
 */
export function pluginManifest(overrides: Record<string, unknown> = {}) {
  return {
    id: "com.sol.test",
    version: "0.1.0",
    engines: { sol: "^0.1.0" },
    name: "测试插件",
    icon: "public/icon.png",
    settingsSchema: { fields: [] },
    commands: [],
    permissions: [],
    ...overrides,
  };
}
