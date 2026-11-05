import { describe, expect, it } from "vite-plus/test";
import type { CommandDescriptor, InputCapsule } from "../../contracts";
import { buildCommandInvocation, capsuleKinds, matchCommands } from "../index";

function capsule(items: InputCapsule["items"]): InputCapsule {
  return { revision: 7, items };
}

const organize: CommandDescriptor = {
  id: "organize-text",
  name: "整理文本",
  accepts: ["text"],
};
const saveFiles: CommandDescriptor = {
  id: "save-files",
  name: "保存文件",
  accepts: ["files", "image"],
};
const toggleDisplay: CommandDescriptor = {
  id: "toggle-display",
  name: "切换展示模式",
  matches: [
    { type: "keyword", value: "切换展示模式", mode: "fuzzy" },
    { type: "keyword", value: "aggregate", mode: "fuzzy" },
  ],
  accepts: [],
};

describe("matchCommands", () => {
  it.each([
    { mode: "exact" as const, value: "copy", query: "COPY", score: 1000 },
    { mode: "prefix" as const, value: "copy", query: "copy original text", score: 940 },
    { mode: "fuzzy" as const, value: "整理文本", query: "zlwb", score: 830 },
    { mode: "regexp" as const, value: "^order-\\d+$", query: "order-123", score: 920 },
  ])("matches 的 $mode 关键词规则独立匹配", ({ mode, value, query, score }) => {
    const command = {
      id: "configured",
      name: "无关名称",
      matches: [{ type: "keyword" as const, value, mode }],
    };
    expect(matchCommands([command], query, null)).toMatchObject([{ command, score }]);
    expect(matchCommands([command], "无关名称", null)).toEqual([]);
  });

  it("关键词规则默认精确，规则之间取最高分且不重复候选", () => {
    const exact = {
      id: "exact",
      name: "指令",
      matches: [{ type: "keyword" as const, value: "copy" }],
    };
    expect(matchCommands([exact], "cop", null)).toEqual([]);
    expect(
      matchCommands(
        [{ ...exact, matches: [{ type: "keyword", value: "copy", mode: "prefix" }] }],
        "cop",
        null,
      ),
    ).toEqual([]);
    const command: CommandDescriptor = {
      ...exact,
      matches: [...exact.matches, { type: "keyword", value: "copy", mode: "prefix" }],
    };
    expect(matchCommands([command], "copy", null)).toMatchObject([{ command, score: 1000 }]);
    expect(matchCommands([{ ...command, matches: [] }], "指令", null)).toEqual([]);
  });

  it("关键词正则拒绝危险模式并遵守原文长度预算", () => {
    const command: CommandDescriptor = {
      id: "regexp",
      name: "指令",
      matches: [{ type: "keyword", value: "^a+$", mode: "regexp" }],
    };
    expect(matchCommands([command], "a".repeat(2048), null)).toHaveLength(1);
    expect(matchCommands([command], "a".repeat(2049), null)).toEqual([]);
    command.matches = [{ type: "keyword", value: "(a+)+", mode: "regexp" }];
    expect(matchCommands([command], "aaa", null)).toEqual([]);
  });

  it("关键词和内容类型同时参与匹配", () => {
    const text = capsule([{ kind: "text", id: "t", text: "原文" }]);
    const files = capsule([{ kind: "files", id: "f", paths: ["C:\\a"], tokens: ["path-1"] }]);

    expect(matchCommands([organize, saveFiles], "整理", text).map((hit) => hit.command.id)).toEqual(
      ["organize-text"],
    );
    expect(matchCommands([organize, saveFiles], "整理", files)).toHaveLength(0);
    expect(
      matchCommands([organize, saveFiles], "保存", files).map((hit) => hit.command.id),
    ).toEqual(["save-files"]);
  });

  it("空查询时按胶囊类型产生候选", () => {
    const image = capsule([{ kind: "image", id: "i", path: "C:\\img.png", width: 10, height: 10 }]);
    expect(matchCommands([organize, saveFiles], "", image).map((hit) => hit.command.id)).toEqual([
      "save-files",
    ]);
    expect(matchCommands([organize, saveFiles], "", null)).toHaveLength(0);
  });

  it("同一命令只返回一次", () => {
    const text = capsule([{ kind: "text", id: "t", text: "原文" }]);
    const duplicate = { ...organize, name: "整理文本（重复）" };
    expect(matchCommands([organize, duplicate], "整理", text)).toHaveLength(1);
  });

  it("没有关键词命中时返回空候选", () => {
    const text = capsule([{ kind: "text", id: "t", text: "原文" }]);
    expect(matchCommands([organize, saveFiles], "zzzz", text)).toHaveLength(0);
  });

  it("命令关键词支持拼音首字母", () => {
    expect(matchCommands([toggleDisplay], "qhzs", null).map((hit) => hit.command.id)).toEqual([
      "toggle-display",
    ]);
    expect(matchCommands([toggleDisplay], "qhz", null).map((hit) => hit.command.id)).toEqual([
      "toggle-display",
    ]);
  });
});

describe("capsuleKinds", () => {
  it("区分文本、图片与路径", () => {
    const kinds = capsuleKinds(
      capsule([
        { kind: "text", id: "t", text: "a" },
        { kind: "image", id: "i", path: "p", width: 1, height: 1 },
        { kind: "files", id: "f", paths: ["p"], tokens: ["path-1"] },
      ]),
    );
    expect([...kinds].sort()).toEqual(["files", "image", "text"]);
  });
});

describe("buildCommandInvocation", () => {
  it("保留原始 query 与完整胶囊", () => {
    const input = capsule([
      { kind: "text", id: "t", text: "  原样  ", html: "<b>原样</b>" },
      { kind: "files", id: "f", paths: ["C:\\a", "C:\\b"], tokens: ["path-1", "path-2"] },
    ]);
    const invocation = buildCommandInvocation(organize, "  整理 原文 ", input);
    expect(invocation.commandId).toBe("organize-text");
    expect(invocation.query).toBe("  整理 原文 ");
    expect(invocation.input).toBe(input);
    expect(invocation.input.items).toHaveLength(2);
  });
});
