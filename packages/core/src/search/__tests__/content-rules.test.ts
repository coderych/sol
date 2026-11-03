import { describe, expect, it } from "vite-plus/test";
import type { CommandDescriptor } from "../../contracts";
import {
  DEFAULT_CONTENT_RULES,
  compileSafeRegex,
  contentCandidates,
  matchContentRules,
  validateContentRules,
  type ContentRule,
} from "../content-rules";

const COMMANDS: CommandDescriptor[] = [
  { id: "sol:open-url", name: "打开链接", keywords: [], accepts: ["text"] },
  { id: "sol:copy-text", name: "复制文本", keywords: [], accepts: ["text"] },
  { id: "sol:reveal-path", name: "显示路径", keywords: [], accepts: ["text"] },
];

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
  it("网址、路径与邮箱逐项匹配", () => {
    const url = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", null);
    const path = matchContentRules(DEFAULT_CONTENT_RULES, "C:\\Users\\YCH\\a.txt", null);
    const email = matchContentRules(DEFAULT_CONTENT_RULES, "a@b.com", null);
    expect(url.map((match) => match.ruleId)).toContain("host:url");
    expect(path.map((match) => match.ruleId)).toContain("host:path");
    expect(email.map((match) => match.ruleId)).toContain("host:email");
  });

  it("有查询文本时即使存在文件胶囊也匹配文本规则", () => {
    const capsule = {
      revision: 1,
      items: [{ kind: "files" as const, id: "f", paths: ["C:\\a.txt"], tokens: ["t"] }],
    };
    const matches = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", capsule);
    expect(matches.map((match) => match.ruleId)).toContain("host:url");
  });

  it("归一化不改业务原文", () => {
    const original = "  https://example.com/A  ";
    matchContentRules(DEFAULT_CONTENT_RULES, original, null);
    expect(original).toBe("  https://example.com/A  ");
  });

  it("超出预算时不将截断前缀误判为完整网址", () => {
    const prefix = `https://example.com/${"a".repeat(2048 - 20)}`;
    expect(matchContentRules(DEFAULT_CONTENT_RULES, prefix, null)).toEqual([
      { ruleId: "host:url", commandIds: ["sol:open-url", "sol:copy-text"] },
    ]);
    expect(matchContentRules(DEFAULT_CONTENT_RULES, `${prefix} invalid tail`, null)).toEqual([]);
  });

  it("只产生宿主已声明命令的候选", () => {
    const matches = matchContentRules(DEFAULT_CONTENT_RULES, "https://example.com", null);
    const candidates = contentCandidates(matches, COMMANDS);
    expect(candidates.map((candidate) => candidate.command.id)).toEqual([
      "sol:open-url",
      "sol:copy-text",
    ]);
  });

  it("内置规则全部通过注册校验", () => {
    expect(validateContentRules(DEFAULT_CONTENT_RULES).ok).toBe(true);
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
