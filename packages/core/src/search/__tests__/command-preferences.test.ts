import { describe, expect, it } from "vite-plus/test";
import { searchColumnar, type ColumnarSearchInput, type CommandDescriptor } from "../../index";

const commands: CommandDescriptor[] = [
  {
    id: "com.example.tools:search:a",
    pluginId: "com.example.tools",
    name: "A 搜索",
    matches: [{ type: "text" }, { type: "image" }],
  },
  {
    id: "com.example.tools:search:b",
    pluginId: "com.example.tools",
    name: "B 搜索",
    matches: [{ type: "text" }, { type: "image" }],
  },
  {
    id: "com.example.tools:copy",
    pluginId: "com.example.tools",
    name: "复制",
    matches: [{ type: "text" }],
  },
];
const snapshot: ColumnarSearchInput = {
  query: "chrome",
  capsule: null,
  now: 1000,
  limit: 20,
  apps: [
    {
      id: "chrome",
      name: "Chrome",
      target: "chrome.exe",
      args: "",
      workingDir: null,
      iconTarget: null,
      source: "start-menu",
    },
  ],
  files: [],
  commands,
  usage: [],
};
const a = commands[0]!.id;
const b = commands[1]!.id;

describe("宿主命令偏好", () => {
  it("停用排除普通和额外候选，重新启用后恢复", () => {
    const disabled = {
      ...snapshot,
      commandPreferences: { [b]: { enabled: false } },
      extraCommands: [{ command: commands[1]!, query: "chrome", score: 1000 }],
    };
    expect(searchColumnar(disabled).results.some((row) => row.commandId === b)).toBe(false);
    expect(
      searchColumnar({
        ...disabled,
        commandPreferences: { [b]: { enabled: true } },
      }).results.some((row) => row.commandId === b),
    ).toBe(true);
  });
  it("最近使用排除停用、已移除和依赖输入的命令", () => {
    const panel: CommandDescriptor = {
      id: "com.example.tools:panel",
      pluginId: "com.example.tools",
      name: "面板",
      type: "ui",
      matches: [{ type: "keyword", value: "panel", mode: "fuzzy" }],
    };
    const hostSettings: CommandDescriptor = {
      id: "sol:settings",
      name: "设置",
      accepts: [],
      matches: [{ type: "keyword", value: "settings", mode: "fuzzy" }],
    };
    const usage = [a, b, panel.id, "com.example.tools:deleted", hostSettings.id, "sol:removed"].map(
      (target) => ({
        key: `command:${target}`,
        target,
        kind: "command" as const,
        title: target,
        useCount: 1,
        lastUsedAt: 1000,
      }),
    );
    const outcome = searchColumnar({
      ...snapshot,
      query: "",
      commands: [...commands, panel, hostSettings],
      usage,
      commandPreferences: { [b]: { enabled: false } },
    });
    expect(outcome.results.map((row) => row.target)).toEqual([panel.id, hostSettings.id]);
    expect(usage).toHaveLength(6);
  });
});
