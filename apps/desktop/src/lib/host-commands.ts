import {
  SYSTEM_SETTINGS,
  type CommandDescriptor,
  type CommandMatchRule,
  type Language,
} from "@sol/core";

export type Translate = (key: string, params?: Record<string, string | number>) => string;

function keywordMatches(values: string[]): CommandMatchRule[] {
  return values.map((value) => ({ type: "keyword", value, mode: "fuzzy" }));
}

/** 宿主内置命令的稳定元数据；搜索与快捷中心共用同一份定义。 */
export function hostCommandDescriptors(
  t: Translate,
  language: Language = "zh-CN",
): CommandDescriptor[] {
  return [
    ...[
      ["sol:plugins", "plugins.title", "插件管理", "plugins"],
      ["sol:show", "command.show", "显示 Sol", "show Sol"],
      ["sol:quick-center", "shortcuts.quickCenter", "快捷中心", "quick center"],
      ["sol:toggle-top", "general.alwaysOnTop", "置顶", "always on top"],
      ["sol:toggle-autostart", "general.autostart", "自启", "autostart"],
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
      id: "sol:settings-detached",
      name: t("more.separate"),
      matches: keywordMatches([t("more.separate"), "detached", "分离窗口", "独立设置"]),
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
      id: "sol:copy-text",
      name: t("command.copyText"),
      matches: [{ type: "text", minLength: 1 }],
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
    ...(navigator.userAgent.includes("Windows")
      ? SYSTEM_SETTINGS.map((entry) => ({
          id: entry.id,
          name: entry.name[language],
          matches: keywordMatches([...Object.values(entry.name), ...entry.keywords]),
          accepts: [],
        }))
      : []),
  ];
}
