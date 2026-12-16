import { describe, expect, it } from "vite-plus/test";
import { analyzeText, formatSql, formatXml } from "../lib/beautify.js";

describe("analyzeText format detection", () => {
  it("detects JSON objects and arrays", () => {
    expect(analyzeText('{"name":"sol"}')?.format).toBe("json");
    expect(analyzeText("[1, 2, 3]")?.format).toBe("json");
    expect(analyzeText('"plain json string"')).toBeNull();
  });

  it("detects XML documents", () => {
    expect(analyzeText('<root><item id="1">x</item></root>')?.format).toBe("xml");
    expect(analyzeText("<root/>")?.format).toBe("xml");
    expect(analyzeText("<https://example.com>")).toBeNull();
  });

  it("detects SQL queries but not prose that starts with a keyword", () => {
    expect(analyzeText("select id, name from users where id = 1")?.format).toBe("sql");
    expect(analyzeText("UPDATE users SET name = 'sol'")?.format).toBe("sql");
    expect(analyzeText("select the file")).toBeNull();
  });

  it("detects YAML maps and mapped lists", () => {
    expect(analyzeText("name: sol\nversion: 2")?.format).toBe("yaml");
    expect(analyzeText("---\nname: sol")?.format).toBe("yaml");
    expect(analyzeText("- name: sol\n  version: 2")?.format).toBe("yaml");
  });

  it("detects Markdown markers", () => {
    expect(analyzeText("# Title\n\nSome text")?.format).toBe("markdown");
    expect(analyzeText("- one\n- two")?.format).toBe("markdown");
    expect(analyzeText("**bold**")?.format).toBe("markdown");
  });

  it("returns null for plain text", () => {
    expect(analyzeText("hello world")).toBeNull();
    expect(analyzeText("https://example.com/path")).toBeNull();
    expect(analyzeText("")).toBeNull();
  });
});

describe("analyzeText beautification", () => {
  it("pretty prints JSON", () => {
    expect(analyzeText('{"name":"sol","count":2}')?.beautified).toEqual({
      code: '{\n  "name": "sol",\n  "count": 2\n}',
    });
    expect(analyzeText('{"name":}')).toBeNull();
  });

  it("renders Markdown without raw HTML or remote images", () => {
    const result = analyzeText(
      "# Title\n\n- one\n\n![tracker](https://evil.example/pixel.png)\n\n<script>alert(1)</script>",
    );
    expect(result?.format).toBe("markdown");
    expect(result?.beautified?.html).toContain("<h1>Title</h1>");
    expect(result?.beautified?.html).toContain("<li>one</li>");
    expect(result?.beautified?.html).not.toContain("<script>");
    expect(result?.beautified?.html).not.toContain("<img");
  });

  it("formats XML with indentation", () => {
    expect(formatXml('<root><item id="1">x</item><empty/></root>')).toBe(
      '<root>\n  <item id="1">\n    x\n  </item>\n  <empty/>\n</root>',
    );
  });

  it("formats SQL clauses on separate lines and uppercases keywords", () => {
    expect(formatSql("select id, name from users where id = 1 and role = 'admin'")).toBe(
      "SELECT id, name\nFROM users\nWHERE id = 1 AND role = 'admin'",
    );
  });

  it("normalizes YAML", () => {
    const result = analyzeText("# note\nname: sol\nlist:\n    - one");
    expect(result?.format).toBe("yaml");
    expect(result?.beautified?.code).toContain("# note");
    expect(result?.beautified?.code).toContain("list:\n  - one");
  });
});
