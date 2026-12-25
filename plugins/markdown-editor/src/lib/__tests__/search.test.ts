import { describe, expect, it } from "vite-plus/test";
import {
  buildSnippet,
  findTextMatches,
  matchesFileName,
  replaceAllText,
  replaceSingleTextMatch,
  searchDocumentLines,
  shouldSkipSearchDirectory,
  splitHighlightSegments,
} from "../search.js";

describe("findTextMatches", () => {
  it("默认忽略大小写并返回准确偏移与行列号", () => {
    const text = "Hello world\nfoo hello BAR\nHELLO";
    const matches = findTextMatches(text, "hello");
    expect(matches).toEqual([
      { start: 0, end: 5, line: 0, column: 0, index: 0 },
      { start: 16, end: 21, line: 1, column: 4, index: 1 },
      { start: 26, end: 31, line: 2, column: 0, index: 2 },
    ]);
  });

  it("支持区分大小写", () => {
    const text = "Alpha alpha ALPHA";
    const matches = findTextMatches(text, "alpha", { caseSensitive: true });
    expect(matches).toHaveLength(1);
    expect(matches[0]).toMatchObject({ start: 6, end: 11, line: 0, column: 6, index: 0 });
  });

  it("遵守 maxMatches 上限且空查询返回空数组", () => {
    expect(findTextMatches("aaa", "")).toEqual([]);
    expect(findTextMatches("", "a")).toEqual([]);
    expect(findTextMatches("a a a a a", "a", { maxMatches: 2 })).toHaveLength(2);
  });
});

describe("buildSnippet", () => {
  it("对超长行以匹配为中心前后截断并补省略号", () => {
    const line = `${"a".repeat(60)}TARGET${"b".repeat(60)}`;
    const snippet = buildSnippet(line, 60, 6, 30);
    expect(snippet.match).toBe("TARGET");
    expect(snippet.before.startsWith("…")).toBe(true);
    expect(snippet.after.endsWith("…")).toBe(true);
  });

  it("去除行首缩进而不影响命中词", () => {
    const line = "    - 搜索测试内容";
    const snippet = buildSnippet(line, 6, 2, 40);
    expect(snippet).toEqual({ before: "- ", match: "搜索", after: "测试内容" });
  });
});

describe("searchDocumentLines", () => {
  it("返回每处命中的行号、序号与高亮摘要", () => {
    const doc = "# 标题\n第一行包含笔记关键词\n第二行也有笔记";
    const lines = searchDocumentLines(doc, "笔记");
    expect(lines).toHaveLength(2);
    expect(lines[0]).toMatchObject({
      line: 1,
      matchIndex: 0,
      snippet: { before: "第一行包含", match: "笔记", after: "关键词" },
    });
    expect(lines[1]).toMatchObject({
      line: 2,
      matchIndex: 1,
      snippet: { before: "第二行也有", match: "笔记", after: "" },
    });
  });
});

describe("matchesFileName & splitHighlightSegments & shouldSkipSearchDirectory", () => {
  it("支持按文件名或相对路径匹配", () => {
    expect(matchesFileName("周报.md", "工作/周报.md", "周报")).toBe(true);
    expect(matchesFileName("周报.md", "工作/周报.md", "工作")).toBe(true);
    expect(matchesFileName("Notes.md", "Notes.md", "notes", false)).toBe(true);
    expect(matchesFileName("Notes.md", "Notes.md", "notes", true)).toBe(false);
  });

  it("按命中区间拆分高亮片段", () => {
    expect(splitHighlightSegments("Markdown 笔记", "down")).toEqual([
      { text: "Mark", matched: false },
      { text: "down", matched: true },
      { text: " 笔记", matched: false },
    ]);
  });

  it("跳过常见构建与依赖目录", () => {
    expect(shouldSkipSearchDirectory("node_modules")).toBe(true);
    expect(shouldSkipSearchDirectory(".git")).toBe(true);
    expect(shouldSkipSearchDirectory("docs")).toBe(false);
  });

  it("支持全文与单处替换（含大小写、全词、正则）", () => {
    const src = "note Note notebook\nnote";
    const whole = replaceAllText(src, "note", "$&doc", { caseSensitive: true, wholeWord: true });
    expect(whole).toEqual({ text: "$&doc Note notebook\n$&doc", count: 2, invalid: false });

    const regex = replaceAllText("h1 h22", "h(\\d+)", "H-$1", { regexp: true });
    expect(regex).toEqual({ text: "H-1 H-22", count: 2, invalid: false });

    const single = replaceSingleTextMatch("foo bar foo", 8, 11, "foo", "baz");
    expect(single).toEqual({ text: "foo bar baz", replaced: true });
  });
});
