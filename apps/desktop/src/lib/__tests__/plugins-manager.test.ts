import { describe, expect, it } from "vite-plus/test";
import type { PluginSummary } from "@sol/core";
import { bulkEnableTargets, sortInstalledPlugins, sortMarketPlugins } from "../plugins-manager.js";

function plugin(id: string, overrides: Partial<PluginSummary> = {}): PluginSummary {
  return {
    id,
    name: id,
    version: "0.1.0",
    description: null,
    enabled: false,
    permissions: [],
    iconUrl: "",
    behaviorAvailability: { autoDetach: false, launchAtStartup: false },
    commands: [],
    settingsForm: { fields: [] },
    settings: { revision: 0, values: {} },
    settingsEntry: null,
    ...overrides,
  };
}

describe("bulk enable targets", () => {
  it("skips broken, incompatible and uninstall-pending rows", () => {
    const plugins = [
      plugin("enabled", { enabled: true }),
      plugin("disabled"),
      plugin("broken", {
        broken: { code: "INVALID_ARGUMENT", message: "旧清单", installedVersion: "0.1.0" },
      }),
      plugin("incompatible", {
        incompatible: { required: ">=99.0.0", current: "0.1.0", message: "版本不兼容" },
      }),
      plugin("pending", { uninstallPending: { removeData: true, error: "中断" } }),
    ];
    expect(bulkEnableTargets(plugins, true).map((item) => item.id)).toEqual(["disabled"]);
    expect(bulkEnableTargets(plugins, false).map((item) => item.id)).toEqual(["enabled"]);
  });

  it("does not target rows already in the requested state", () => {
    const plugins = [plugin("on", { enabled: true }), plugin("off")];
    expect(bulkEnableTargets(plugins, true).map((item) => item.id)).toEqual(["off"]);
    expect(bulkEnableTargets(plugins, false).map((item) => item.id)).toEqual(["on"]);
    expect(bulkEnableTargets([plugin("empty")], false)).toEqual([]);
  });

  it("returns enable targets even when broken rows appear first", () => {
    const plugins = [
      plugin("broken", {
        broken: { code: "INVALID_ARGUMENT", message: "旧清单", installedVersion: "0.1.0" },
      }),
      plugin("disabled"),
      plugin("gone", { uninstallPending: { removeData: false, error: "中断" } }),
    ];
    expect(bulkEnableTargets(plugins, true)).toHaveLength(1);
    expect(bulkEnableTargets(plugins, true)[0]!.id).toBe("disabled");
  });
});

describe("plugin list ordering", () => {
  it("sorts installed plugins by last used time and puts never-used ones last", () => {
    const plugins = [
      plugin("never", { name: "Bravo" }),
      plugin("old", { name: "Zulu", lastUsedAt: 100 }),
      plugin("new", { name: "Alpha", lastUsedAt: 300 }),
      plugin("same", { name: "Beta", lastUsedAt: 300 }),
    ];
    expect(sortInstalledPlugins(plugins).map((item) => item.id)).toEqual([
      "new",
      "same",
      "old",
      "never",
    ]);
  });

  it("sorts market plugins by published time and keeps unknown-time order", () => {
    const entries = [
      { id: "a", publishedAt: 100 },
      { id: "b" },
      { id: "c", publishedAt: 300 },
      { id: "d", publishedAt: null },
      { id: "e", publishedAt: 300 },
    ];
    expect(sortMarketPlugins(entries).map((item) => item.id)).toEqual(["c", "e", "a", "b", "d"]);
  });
});
