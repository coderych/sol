import { describe, expect, it } from "vite-plus/test";
import { beautifyText, detectTextFormat, formatSql, formatXml } from "../lib/beautify.js";

describe("detectTextFormat", () => {
  it("detects JSON objects and arrays", () => {
    expect(detectTextFormat('{"name":"sol"}')).toBe("json");
    expect(detectTextFormat("[1, 2, 3]")).toBe("json");
    expect(detectTextFormat('"plain json string"')).toBeNull();
  });

  it("detects XML documents", () => {
    expect(detectTextFormat('<root><item id="1">x</item></root>')).toBe("xml");
    expect(detectTextFormat("<root/>")).toBe("xml");
    expect(detectTextFormat("<https://example.com>")).toBeNull();
  });

  it("detects SQL queries but not prose that starts with a keyword", () => {
    expect(detectTextFormat("select id, name from users where id = 1")).toBe("sql");
    expect(detectTextFormat("UPDATE users SET name = 'sol'")).toBe("sql");
    expect(detectTextFormat("select the file")).toBeNull();
  });

  it("detects YAML maps and mapped lists", () => {
    expect(detectTextFormat("name: sol\nversion: 2")).toBe("yaml");
    expect(detectTextFormat("---\nname: sol")).toBe("yaml");
    expect(detectTextFormat("- name: sol\n  version: 2")).toBe("yaml");
  });

  it("detects Markdown markers", () => {
    expect(detectTextFormat("# Title\n\nSome text")).toBe("markdown");
    expect(detectTextFormat("- one\n- two")).toBe("markdown");
    expect(detectTextFormat("**bold**")).toBe("markdown");
  });

  it("returns null for plain text", () => {
    expect(detectTextFormat("hello world")).toBeNull();
    expect(detectTextFormat("https://example.com/path")).toBeNull();
    expect(detectTextFormat("")).toBeNull();
  });
});

describe("beautifyText", () => {
  it("pretty prints JSON", () => {
    expect(beautifyText('{"name":"sol","count":2}', "json")).toEqual({
      code: '{\n  "name": "sol",\n  "count": 2\n}',
    });
    expect(beautifyText('{"name":}', "json")).toBeNull();
  });

  it("renders Markdown without raw HTML", () => {
    const result = beautifyText("# Title\n\n- one\n\n<script>alert(1)</script>", "markdown");
    expect(result?.html).toContain("<h1>Title</h1>");
    expect(result?.html).toContain("<li>one</li>");
    expect(result?.html).not.toContain("<script>");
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
    const result = beautifyText("# note\nname: sol\nlist:\n    - one", "yaml");
    expect(result?.code).toContain("# note");
    expect(result?.code).toContain("list:\n  - one");
  });
});
