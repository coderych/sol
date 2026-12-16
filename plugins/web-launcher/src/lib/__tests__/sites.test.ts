import { describe, expect, it } from "vite-plus/test";
import { findSite, normalizeSiteUrl, readSites } from "../sites.js";

describe("normalizeSiteUrl", () => {
  it("补全缺少的协议", () => {
    expect(normalizeSiteUrl("example.com/docs")).toBe("https://example.com/docs");
    expect(normalizeSiteUrl("  www.example.com  ")).toBe("https://www.example.com");
  });

  it("保留 http 与查询参数", () => {
    expect(normalizeSiteUrl("http://example.com/search?q=1")).toBe("http://example.com/search?q=1");
  });

  it("拒绝非 http(s) 与空地址", () => {
    expect(normalizeSiteUrl("javascript:alert(1)")).toBeNull();
    expect(normalizeSiteUrl("ftp://example.com")).toBeNull();
    expect(normalizeSiteUrl("")).toBeNull();
    expect(normalizeSiteUrl("   ")).toBeNull();
    expect(normalizeSiteUrl("not a url")).toBeNull();
    expect(normalizeSiteUrl("localhost")).toBeNull();
  });

  it("允许本机调试地址", () => {
    expect(normalizeSiteUrl("localhost:5173")).toBe("https://localhost:5173");
    expect(normalizeSiteUrl("http://localhost")).toBe("http://localhost");
    expect(normalizeSiteUrl("https://localhost")).toBe("https://localhost");
    expect(normalizeSiteUrl("http://127.0.0.1:8080")).toBe("http://127.0.0.1:8080");
  });
});

describe("site index", () => {
  const sites = readSites([
    { id: "a", name: "示例", url: "example.com" },
    { id: "b", name: 2, url: "bad" },
    "invalid",
  ]);

  it("忽略结构不完整的条目", () => {
    expect(sites).toEqual([{ id: "a", name: "示例", url: "example.com" }]);
  });

  it("按 variantId 查找，缺失时返回 null", () => {
    expect(findSite(sites, "a")?.name).toBe("示例");
    expect(findSite(sites, "missing")).toBeNull();
    expect(findSite(sites, undefined)).toBeNull();
  });
});
