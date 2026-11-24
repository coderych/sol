import { describe, expect, it } from "vite-plus/test";
import { ENGINES, searchUrl, stripAlias } from "../engines.js";

describe("search engines", () => {
  it("builds encoded URLs for every engine", () => {
    expect(searchUrl("google", "a b&c")).toBe("https://www.google.com/search?q=a%20b%26c");
    expect(searchUrl("bing", "天气")).toBe(
      `https://www.bing.com/search?q=${encodeURIComponent("天气")}`,
    );
    expect(searchUrl("baidu", "测试")).toBe(
      `https://www.baidu.com/s?wd=${encodeURIComponent("测试")}`,
    );
    expect(searchUrl("duckduckgo", "hello")).toBe("https://duckduckgo.com/?q=hello");
    for (const engine of Object.values(ENGINES)) {
      expect(engine.base.startsWith("https://")).toBe(true);
    }
  });

  it("strips only complete alias tokens", () => {
    expect(stripAlias("google rust", ENGINES.google.aliases)).toBe("rust");
    expect(stripAlias("g: rust", ENGINES.google.aliases)).toBe("rust");
    expect(stripAlias("谷歌 天气", ENGINES.google.aliases)).toBe("天气");
    expect(stripAlias("golang", ENGINES.google.aliases)).toBe("golang");
    expect(stripAlias("google", ENGINES.google.aliases)).toBe("");
    expect(stripAlias("bing news", ENGINES.google.aliases)).toBe("bing news");
    expect(stripAlias("ddg rust", ENGINES.duckduckgo.aliases)).toBe("rust");
  });

  it("returns the trimmed query when no alias matches", () => {
    expect(stripAlias("  hello world  ", ENGINES.bing.aliases)).toBe("hello world");
  });
});
