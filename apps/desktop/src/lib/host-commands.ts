import type { CommandDescriptor } from "@sol/core";

export type Translate = (key: string, params?: Record<string, string | number>) => string;

/** 宿主内置命令的稳定元数据；搜索与快捷中心共用同一份定义。 */
export function hostCommandDescriptors(t: Translate): CommandDescriptor[] {
  return [
    ...[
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
      keywords: [zh!, en!],
      accepts: [],
    })),
    {
      id: "sol:settings",
      name: t("search.settings"),
      keywords: [t("search.settings"), "settings", "设置", "偏好"],
      accepts: [],
    },
    {
      id: "sol:settings-detached",
      name: t("more.separate"),
      keywords: [t("more.separate"), "detached", "分离窗口", "独立设置"],
      accepts: [],
    },
    {
      id: "sol:rescan",
      name: t("command.rescanApps"),
      keywords: [t("command.rescanApps"), "reindex apps", "重建应用索引"],
      accepts: [],
    },
    {
      id: "sol:rescan-files",
      name: t("command.rescanFiles"),
      keywords: [t("command.rescanFiles"), "reindex files", "重建文件索引"],
      accepts: [],
    },
    {
      id: "sol:clear-cache",
      name: t("command.clearCache"),
      keywords: [t("command.clearCache"), "clear cache", "清理缓存"],
      accepts: [],
    },
    {
      id: "sol:toggle-display",
      name: t("command.toggleDisplay"),
      keywords: [
        t("command.toggleDisplay"),
        "aggregate",
        "list mode",
        "切换展示模式",
        "聚合模式",
        "列表模式",
      ],
      accepts: [],
    },
    {
      id: "sol:open-url",
      name: t("command.openUrl"),
      keywords: [t("command.openUrl"), "open url", "打开链接"],
      accepts: [],
    },
    {
      id: "sol:copy-text",
      name: t("command.copyText"),
      keywords: [t("command.copyText"), "copy", "复制文本"],
      accepts: [],
    },
    {
      id: "sol:reveal-path",
      name: t("command.revealPath"),
      keywords: [t("command.revealPath"), "reveal", "显示路径", "定位文件"],
      accepts: [],
    },
    {
      id: "sol:quit",
      name: t("more.quit"),
      keywords: [t("more.quit"), "quit", "退出"],
      accepts: [],
    },
  ];
}
