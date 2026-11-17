import { describe, expect, it } from "vite-plus/test";
import {
  bestMatches,
  searchColumnar,
  type ColumnarSearchInput,
  type CommandDescriptor,
} from "../../index";

const commands: CommandDescriptor[] = [
  {
    id: "com.example.tools:search:a",
    pluginId: "com.example.tools",
    name: "A 搜索",
    role: "text-search",
    matches: [{ type: "text" }, { type: "image" }],
  },
  {
    id: "com.example.tools:search:b",
    pluginId: "com.example.tools",
    name: "B 搜索",
    role: "text-search",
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
  it("首选只改变顺序，匹配分数、候选与最佳匹配成员保持一致", () => {
    const normal = searchColumnar(snapshot).results;
    const preferred = searchColumnar({ ...snapshot, preferredTextSearchCommandId: b }).results;
    expect(preferred[0]!.commandId).toBe(b);
    const scores = (rows: typeof normal) =>
      rows
        .map(({ id, baseScore, score }) => ({ id, baseScore, score }))
        .sort((left, right) => left.id.localeCompare(right.id));
    expect(scores(preferred)).toEqual(scores(normal));
    expect(
      bestMatches(preferred)
        .map((row) => row.id)
        .sort(),
    ).toEqual(
      bestMatches(normal)
        .map((row) => row.id)
        .sort(),
    );
    expect(
      searchColumnar({ ...snapshot, preferredTextSearchCommandId: b, limit: 1 }).results[0]!
        .commandId,
    ).toBe(b);
  });
  it.each(["com.example.tools:missing", commands[2]!.id])(
    "不可用或非文本搜索首选 %s 使用原排序",
    (id) => {
      expect(searchColumnar({ ...snapshot, preferredTextSearchCommandId: id }).results).toEqual(
        searchColumnar(snapshot).results,
      );
    },
  );
  it("首选不绕过匹配规则", () => {
    const input = {
      ...snapshot,
      commands: [{ ...commands[1]!, matches: [{ type: "text" as const, format: "url" as const }] }],
    };
    expect(searchColumnar({ ...input, preferredTextSearchCommandId: b }).results).toEqual(
      searchColumnar(input).results,
    );
  });
  it("文本胶囊应用首选，纯图片胶囊使用正常排序", () => {
    const text = searchColumnar({
      ...snapshot,
      query: "",
      capsule: { revision: 1, items: [{ kind: "text", id: "text", text: "输入" }] },
      preferredTextSearchCommandId: b,
    });
    expect(text.results[0]!.commandId).toBe(b);
    const image: ColumnarSearchInput = {
      ...snapshot,
      query: "",
      capsule: {
        revision: 1,
        items: [
          {
            kind: "image",
            id: "image",
            path: "controlled",
            width: 1,
            height: 1,
            mimeType: "image/png",
          },
        ],
      },
    };
    expect(searchColumnar({ ...image, preferredTextSearchCommandId: b }).results).toEqual(
      searchColumnar(image).results,
    );
  });
  it("停用排除普通和额外候选，重新启用后恢复", () => {
    const disabled = {
      ...snapshot,
      preferredTextSearchCommandId: b,
      commandPreferences: { [b]: { enabled: false } },
      extraCommands: [{ command: commands[1]!, query: "chrome", score: 1000 }],
    };
    expect(searchColumnar(disabled).results.some((row) => row.commandId === b)).toBe(false);
    expect(
      searchColumnar({ ...disabled, commandPreferences: { [b]: { enabled: true } } }).results[0]!
        .commandId,
    ).toBe(b);
  });
  it("最近使用排除停用和已移除插件命令，保留统计和可用命令", () => {
    const usage = [a, b, "com.example.tools:deleted", "sol:copy-text"].map((target) => ({
      key: `command:${target}`,
      target,
      kind: "command" as const,
      title: target,
      useCount: 1,
      lastUsedAt: 1000,
    }));
    const outcome = searchColumnar({
      ...snapshot,
      query: "",
      usage,
      commandPreferences: { [b]: { enabled: false } },
    });
    expect(outcome.results.map((row) => row.target)).toEqual([a, "sol:copy-text"]);
    expect(usage).toHaveLength(4);
  });
});
