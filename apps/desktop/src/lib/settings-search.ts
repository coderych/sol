import { matchesTranslations } from "@/composables/use-i18n";

const generalGroups = {
  backup: ["backup"],
  clipboardHistory: ["clipboardHistory"],
  appearance: ["appearance", "theme", "language", "animations", "displayMode"],
  behavior: [
    "behavior",
    "autostart",
    "showHotkeyHint",
    "showResultPath",
    "showHostCommands",
    "showRecent",
    "maxResults",
  ],
  search: [
    "search",
    "autoPaste",
    "clearAfterLaunch",
    "spaceToOpen",
    "clearSearchIdle",
    "returnToSearch",
    "pluginSessionIdle",
    "pluginReturnSeconds",
    "placeholder",
  ],
  window: ["window", "position", "windowTop", "blur", "alwaysOnTop", "logLevel"],
  index: ["index", "reindex", "fileSearch", "maintenance", "clearCache"],
};

export function matchesGeneralGroup(
  group: keyof typeof generalGroups | "reset",
  query: string,
): boolean {
  const prefixes =
    group === "reset"
      ? ["settings.resetGeneral"]
      : generalGroups[group].map((key) => `general.${key}`);
  return matchesTranslations(query, ["nav.general", ...prefixes]);
}

export function matchesSettingsSection(
  section: "general" | "shortcuts" | "plugins" | "schedules" | "sync" | "about",
  query: string,
): boolean {
  if (section === "general") {
    return [...Object.keys(generalGroups), "reset"].some((group) =>
      matchesGeneralGroup(group as keyof typeof generalGroups | "reset", query),
    );
  }
  if (section === "sync") {
    return matchesTranslations(query, ["nav.sync", "workspace."]);
  }
  return matchesTranslations(query, [`nav.${section}`, `${section}.`]);
}
