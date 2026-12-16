import {
  systemSettingsForPlatform,
  type CommandDescriptor,
  type CommandMatchRule,
  type Language,
  type SystemSettingPlatform,
} from "@sol/core";

export type Translate = (key: string, params?: Record<string, string | number>) => string;

function keywordMatches(values: string[]): CommandMatchRule[] {
  return values.map((value) => ({ type: "keyword", value, mode: "fuzzy" }));
}

function normalizePlatform(platform?: string | null): SystemSettingPlatform | null {
  const source = (
    platform ?? (typeof navigator !== "undefined" ? navigator.userAgent : "")
  ).toLowerCase();
  if (source === "windows" || source === "win32" || source.includes("windows")) return "windows";
  if (source === "macos" || source === "darwin" || source.includes("mac")) return "macos";
  if (source === "linux" || source.includes("linux")) return "linux";
  return null;
}

/** 宿主内置命令的稳定元数据；搜索与快捷中心共用同一份定义。 */
export function hostCommandDescriptors(
  t: Translate,
  language: Language = "zh-CN",
  platform?: string | null,
): CommandDescriptor[] {
  const resolvedPlatform = normalizePlatform(platform);
  const systemSettings = resolvedPlatform ? systemSettingsForPlatform(resolvedPlatform) : [];
  return [
    ...[
      ["sol:plugins", "plugins.title", "插件管理", "plugins"],
      ["sol:quick-center", "shortcuts.quickCenter", "快捷中心", "quick center"],
      ["sol:config", "command.config", "配置目录", "configuration folder"],
      ["sol:logs", "command.logs", "日志", "logs"],
      ["sol:about", "more.about", "关于", "about"],
    ].map(([id, label, zh, en]) => ({
      id: id!,
      name: t(label!),
      matches: keywordMatches([t(label!), zh!, en!]),
      accepts: [],
    })),
    {
      id: "sol:settings",
      name: t("search.settings"),
      matches: keywordMatches([t("search.settings"), "settings", "设置", "偏好"]),
      accepts: [],
    },
    {
      id: "sol:rescan",
      name: t("command.rescanApps"),
      matches: keywordMatches([t("command.rescanApps"), "reindex apps", "重建应用索引"]),
      accepts: [],
    },
    {
      id: "sol:rescan-files",
      name: t("command.rescanFiles"),
      matches: keywordMatches([t("command.rescanFiles"), "reindex files", "重建文件索引"]),
      accepts: [],
    },
    {
      id: "sol:clear-cache",
      name: t("command.clearCache"),
      matches: keywordMatches([t("command.clearCache"), "clear cache", "清理缓存"]),
      accepts: [],
    },
    {
      id: "sol:toggle-display",
      name: t("command.toggleDisplay"),
      matches: keywordMatches([
        t("command.toggleDisplay"),
        "aggregate",
        "list mode",
        "切换展示模式",
        "聚合模式",
        "列表模式",
      ]),
      accepts: [],
    },
    {
      id: "sol:open-url",
      name: t("command.openUrl"),
      matches: [{ type: "text", format: "url" }],
    },
    {
      id: "sol:reveal-path",
      name: t("command.revealPath"),
      matches: [{ type: "text", format: "path" }, { type: "paths" }],
    },
    {
      id: "sol:open-path",
      name: t("command.openPath"),
      matches: [{ type: "text", format: "path" }],
    },
    {
      id: "sol:open-file",
      name: t("command.openFile"),
      matches: [{ type: "file" }],
    },
    {
      id: "sol:open-directory",
      name: t("command.openDirectory"),
      matches: [{ type: "folder" }],
    },
    {
      id: "sol:copy-path",
      name: t("command.copyPath"),
      matches: [{ type: "text", format: "path" }, { type: "paths" }],
    },
    {
      id: "sol:quit",
      name: t("more.quit"),
      matches: keywordMatches([t("more.quit"), "quit", "退出"]),
      accepts: [],
    },
    ...systemSettings.map((entry) => {
      const localizedName =
        (resolvedPlatform ? entry.platformName?.[resolvedPlatform]?.[language] : undefined) ??
        entry.name[language];
      const allNames = [
        ...Object.values(entry.name),
        ...(resolvedPlatform && entry.platformName?.[resolvedPlatform]
          ? Object.values(entry.platformName[resolvedPlatform]!)
          : []),
      ];
      return {
        id: entry.id,
        name: localizedName,
        matches: keywordMatches([...new Set([...allNames, ...entry.keywords])]),
        accepts: [],
      };
    }),
  ];
}
