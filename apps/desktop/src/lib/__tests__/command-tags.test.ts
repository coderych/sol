import { describe, expect, it } from "vite-plus/test";
import type { CommandMatchRule } from "@sol/core";
import { uniqueCommandMatches } from "../command-tags.js";

describe("uniqueCommandMatches", () => {
  it("合并同值 keyword 规则并保留首次出现的顺序", () => {
    const matches: CommandMatchRule[] = [
      { type: "keyword", value: "搜索引擎", mode: "prefix" },
      { type: "keyword", value: "search", mode: "prefix" },
      { type: "keyword", value: "搜索引擎", mode: "fuzzy" },
      { type: "keyword", value: "搜索面板", mode: "fuzzy" },
    ];
    expect(uniqueCommandMatches(matches)).toEqual([
      { type: "keyword", value: "搜索引擎", mode: "prefix" },
      { type: "keyword", value: "search", mode: "prefix" },
      { type: "keyword", value: "搜索面板", mode: "fuzzy" },
    ]);
  });

  it("相同内容类型的标签只保留一次", () => {
    const matches: CommandMatchRule[] = [
      { type: "text", minLength: 1 },
      { type: "text", minLength: 3 },
      { type: "image" },
      { type: "image", mimeTypes: ["image/png"] },
      { type: "file", extensions: ["pdf"] },
    ];
    expect(uniqueCommandMatches(matches)).toEqual([
      { type: "text", minLength: 1 },
      { type: "image" },
      { type: "file", extensions: ["pdf"] },
    ]);
  });

  it("空清单返回空数组", () => {
    expect(uniqueCommandMatches(undefined)).toEqual([]);
    expect(uniqueCommandMatches([])).toEqual([]);
  });
});
