import { describe, expect, it } from "vite-plus/test";
import type { CommandDescriptor } from "../../contracts";
import {
  commandContentRules,
  compileSafeRegex,
  contentCandidates,
  matchContentRules,
  matchCommandContents,
  matchCommands,
  validateCommandMatches,
  validateContentRules,
  type ContentRule,
} from "../index";

const COMMANDS: CommandDescriptor[] = [
  { id: "sol:open-url", name: "打开链接", matches: [{ type: "text", format: "url" }] },
  { id: "sol:copy-text", name: "复制文本", matches: [{ type: "text", minLength: 1 }] },
  {
    id: "sol:reveal-path",
    name: "显示路径",
    matches: [{ type: "text", format: "path" }, { type: "paths" }],
  },
  { id: "sol:open-path", name: "打开路径", matches: [{ type: "text", format: "path" }] },
  { id: "sol:open-file", name: "打开文件", matches: [{ type: "file" }] },
  { id: "sol:open-directory", name: "打开文件夹", matches: [{ type: "folder" }] },
  {
    id: "sol:copy-path",
    name: "复制路径",
    matches: [{ type: "text", format: "path" }, { type: "paths" }],
  },
];
const DEFAULT_CONTENT_RULES = commandContentRules(COMMANDS);

describe("compileSafeRegex", () => {
  it("拒绝回引、后顾与嵌套量词", () => {
    expect(compileSafeRegex("(a)\\1").ok).toBe(false);
    expect(compileSafeRegex("(?<=a)b").ok).toBe(false);
    expect(compileSafeRegex("(a+)+").ok).toBe(false);
    expect(compileSafeRegex("(a|aa)+").ok).toBe(false);
  });

  it("拒绝超长表达式和未知标志", () => {
    expect(compileSafeRegex("a".repeat(201)).ok).toBe(false);
    expect(compileSafeRegex("abc", "g").ok).toBe(false);
  });

  it("安全表达式可编译", () => {
    const result = compileSafeRegex("^v\\d+$", "i");
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.regex.test("V12")).toBe(true);
    }
  });
});

describe("content rules", () => {
  it("matches 支持文本长度、格式和正则约束", () => {
    const command: CommandDescriptor = {
      id: "plugin:limited",
      name: "处理编号",
      matches: [{ type: "text", minLength: 2, maxLength: 4, regexp: "^a+$" }],
    };
    expect(matchCommandContents([command], "aa", null)).toMatchObject([{ command, score: 720 }]);
    for (const query of ["a", "aaaaa", "ab"]) {
      expect(matchCommandContents([command], query, null)).toEqual([]);
    }
    command.matches = [{ type: "text", format: "url", regexp: "^https://" }];
    expect(matchCommandContents([command], "https://example.com", null)).toHaveLength(1);
    expect(matchCommandContents([command], "http://example.com", null)).toEqual([]);
    expect(matchCommandContents([command], "https://?", null)).toEqual([]);
  });

  it("同一指令可以 OR 声明关键词和文本匹配，并取最高分", () => {
    const command: CommandDescriptor = {
      id: "plugin:copy",
      name: "复制输入",
      matches: [
        { type: "keyword", value: "copy" },
        { type: "text", minLength: 1 },
      ],
    };
    expect(matchCommands([command], "copy", null)).toMatchObject([{ command, score: 1000 }]);
    expect(matchCommands([command], "普通内容", null)).toMatchObject([{ command, score: 600 }]);
    const input = { revision: 1, items: [{ kind: "text" as const, id: "t", text: "胶囊原文" }] };
    expect(matchCommandContents([command], "", input)).toMatchObject([{ command, score: 600 }]);
    expect(input.items[0]!.text).toBe("胶囊原文");
  });

  it("matches 配置拒绝无效长度、危险正则和空关键词", () => {
    expect(validateCommandMatches(COMMANDS).ok).toBe(true);
    const commands: CommandDescriptor[] = [
      {
        id: "bad",
        name: "错误配置",
        matches: [
          { type: "text", minLength: 5, maxLength: 2, regexp: "(a+)+" },
          { type: "text", minLength: -1 },
          { type: "keyword", value: "" },
          { type: "keyword", value: "(a+)+", mode: "regexp" },
        ],
      },
    ];
    const result = validateCommandMatches(commands);
    expect(result.ok).toBe(false);
    expect(result.errors).toHaveLength(5);
  });

  it.each([
    { kinds: ["file" as const], expected: ["sol:open-file"] },
    { kinds: ["folder" as const], expected: ["sol:open-directory"] },
    {
      kinds: ["file" as const, "folder" as const],
      expected: ["sol:open-file", "sol:open-directory"],
    },
  ])("文件胶囊按真实类型提供操作（%#）", ({ kinds, expected }) => {
    const capsule = {
      revision: 1,
      items: [
        {
          kind: "files" as const,
          id: "files",
          paths: kinds.map((_, index) => `C:/item-${index}`),
          tokens: kinds.map((_, index) => `token-${index}`),
          kinds,
        },
      ],
    };
    const ids = contentCandidates(
      matchContentRules(DEFAULT_CONTENT_RULES, "", capsule),
      COMMANDS,
    ).map((candidate) => candidate.command.id);
    expect(ids).toEqual(expect.arrayContaining(["sol:reveal-path", "sol:copy-path", ...expected]));
    expect(ids).not.toContain("sol:copy-text");
    expect(ids).not.toContain("sol:open-path");
    expect(ids).toHaveLength(2 + expected.length);
    for (const id of ["sol:open-file", "sol:open-directory"])
      expect(ids.includes(id)).toBe(expected.includes(id));
  });

  it.each(["C:\\Users\\Alice\\a.txt", '"C:\\My Documents\\a.txt"', "C:\\", "/home/user/docs"])(
    "输入绝对路径提供打开、定位和复制（%#）",
    (text) => {
      const ids = contentCandidates(
        matchContentRules(DEFAULT_CONTENT_RULES, text, null),
        COMMANDS,
      ).map((candidate) => candidate.command.id);
      expect(ids).toEqual(
        expect.arrayContaining(["sol:open-path", "sol:reveal-path", "sol:copy-path"]),
      );
      expect(ids).not.toContain("sol:open-file");
      expect(ids).not.toContain("sol:open-directory");
    },
  );
  it("网址、路径与文本逐项匹配", () => {
    const url = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", null);
    const path = matchContentRules(DEFAULT_CONTENT_RULES, "C:\\Users\\Alice\\a.txt", null);
    const email = matchContentRules(DEFAULT_CONTENT_RULES, "a@b.com", null);
    expect(url.flatMap((match) => match.commandIds)).toContain("sol:open-url");
    expect(path.flatMap((match) => match.commandIds)).toContain("sol:open-path");
    expect(email.flatMap((match) => match.commandIds)).toContain("sol:copy-text");
  });

  it.each(["普通文本", "12345", "第一行\n第二行", "  保留首尾空白\r\n", "长文本".repeat(2000)])(
    "非空文本可复制，不受正则长度预算限制（%#）",
    (text) => {
      const candidates = contentCandidates(
        matchContentRules(DEFAULT_CONTENT_RULES, text, null),
        COMMANDS,
      );
      expect(candidates.map((candidate) => candidate.command.id)).toEqual(["sol:copy-text"]);
    },
  );

  it.each(["", " \t\r\n", "\u3000"])("空白内容不匹配复制文本（%#）", (text) => {
    expect(matchContentRules(DEFAULT_CONTENT_RULES, text, null)).toEqual([]);
  });

  it("只有图片时不匹配文本规则", () => {
    const capsule = {
      revision: 1,
      items: [{ kind: "image" as const, id: "i", path: "C:/image.png", width: 10, height: 10 }],
    };
    expect(matchContentRules(DEFAULT_CONTENT_RULES, "", capsule)).toEqual([]);
  });

  it.each([
    "https://example.com/a?b=1#c",
    "  HTTPS://example.com/A  ",
    "http://localhost:1420/",
    "https://[::1]:8080/",
    "https://例子.测试/路径",
    `https://example.com/${"a".repeat(3000)}`,
  ])("有效的 HTTP(S) 地址同时匹配打开和复制（%#）", (text) => {
    const candidates = contentCandidates(
      matchContentRules(DEFAULT_CONTENT_RULES, text, null),
      COMMANDS,
    );
    expect(candidates.map((candidate) => candidate.command.id)).toEqual([
      "sol:open-url",
      "sol:copy-text",
    ]);
  });

  it.each([
    "https://?",
    "https://",
    "https://[invalid]/",
    "https://example.com:99999/",
    "https://example.com\n备注",
    "https://example.com/a b",
    "www.example.com",
    "mailto:a@b.com",
    "javascript:alert(1)",
  ])("无效或非 HTTP(S) 文本只匹配复制（%#）", (text) => {
    const candidates = contentCandidates(
      matchContentRules(DEFAULT_CONTENT_RULES, text, null),
      COMMANDS,
    );
    expect(candidates.map((candidate) => candidate.command.id)).toEqual(["sol:copy-text"]);
  });

  it("有查询文本时即使存在文件胶囊也匹配文本规则", () => {
    const capsule = {
      revision: 1,
      items: [{ kind: "files" as const, id: "f", paths: ["C:\\a.txt"], tokens: ["t"] }],
    };
    const matches = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", capsule);
    expect(matches.flatMap((match) => match.commandIds)).toContain("sol:open-url");
  });

  it("归一化不改业务原文", () => {
    const original = "  https://example.com/A  ";
    matchContentRules(DEFAULT_CONTENT_RULES, original, null);
    expect(original).toBe("  https://example.com/A  ");
  });

  it("超出预算时不将截断前缀误判为完整网址", () => {
    const prefix = `https://example.com/${"a".repeat(2048 - 20)}`;
    const candidates = contentCandidates(
      matchContentRules(DEFAULT_CONTENT_RULES, `${prefix} invalid tail`, null),
      COMMANDS,
    );
    expect(candidates.map((candidate) => candidate.command.id)).toEqual(["sol:copy-text"]);
  });

  it("自定义正则仍受完整输入长度预算限制", () => {
    const rules: ContentRule[] = [
      {
        id: "custom",
        inputKinds: ["text"],
        types: ["regex"],
        regex: "^a+$",
        commandIds: ["sol:copy-text"],
      },
    ];
    expect(matchContentRules(rules, "a".repeat(2048), null)).toHaveLength(1);
    expect(matchContentRules(rules, "a".repeat(2049), null)).toEqual([]);
  });

  it("多行与前缀内容正则在长文本下按前缀预算匹配", () => {
    const rules: ContentRule[] = [
      {
        id: "markdown",
        inputKinds: ["text"],
        types: ["regex"],
        regex: "^#{1,6}[ \\t]+\\S",
        regexFlags: "m",
        commandIds: ["sol:copy-text"],
      },
    ];
    const longMarkdown = `# 需求规格说明书\n\n${"正文内容。".repeat(2000)}`;
    expect(matchContentRules(rules, longMarkdown, null)).toHaveLength(1);
  });

  it("只产生宿主已声明命令的候选", () => {
    const matches = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", null);
    const candidates = contentCandidates(matches, COMMANDS);
    expect(candidates.map((candidate) => candidate.command.id)).toEqual([
      "sol:open-url",
      "sol:copy-text",
    ]);
    expect(candidates.map((candidate) => candidate.score)).toEqual([720, 600]);
  });

  it("同一命令同时命中文本与具体规则时只保留最高分", () => {
    const rules: ContentRule[] = [
      ...DEFAULT_CONTENT_RULES,
      { id: "custom:url", inputKinds: ["text"], types: ["url"], commandIds: ["sol:copy-text"] },
    ];
    const candidates = contentCandidates(
      matchContentRules(rules, "https://example.com", null),
      COMMANDS,
    );
    expect(candidates.filter((candidate) => candidate.command.id === "sol:copy-text")).toEqual([
      { command: COMMANDS[1], score: 720 },
    ]);
  });

  it("内置规则全部通过注册校验", () => {
    expect(validateContentRules(DEFAULT_CONTENT_RULES).ok).toBe(true);
  });

  it("window 匹配规则不会被误归类为文件规则", () => {
    const command: CommandDescriptor = {
      id: "plugin:window-tool",
      name: "窗口工具",
      matches: [{ type: "window", app: "Code", titleRegexp: ".*\\.ts$" }],
    };
    expect(commandContentRules([command])).toEqual([]);
    const capsule = {
      revision: 1,
      items: [
        {
          kind: "files" as const,
          id: "f",
          paths: ["C:/a.ts"],
          tokens: ["t"],
          kinds: ["file" as const],
        },
      ],
    };
    expect(matchCommandContents([command], "", capsule)).toEqual([]);
  });

  it("注册时拒绝非法规则", () => {
    const rules: ContentRule[] = [
      { id: "bad", inputKinds: ["text"], types: ["regex"], regex: "(a+)+", commandIds: [] },
    ];
    const result = validateContentRules(rules);
    expect(result.ok).toBe(false);
    expect(result.errors.length).toBeGreaterThan(0);
  });
});
