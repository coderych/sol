import { describe, expect, it } from "vite-plus/test";
import { parseQuickOpenQuery, scoreFuzzyMatch, searchTextLines } from "../search.js";

describe("quick open and workspace text search", () => {
  it("parses goto line, command palette, and file:line queries", () => {
    expect(parseQuickOpenQuery(":42")).toEqual({ mode: "goto", query: "42", line: 42 });
    expect(parseQuickOpenQuery(">format json")).toEqual({
      mode: "commands",
      query: "format json",
      line: null,
    });
    expect(parseQuickOpenQuery("src/App.vue:120")).toEqual({
      mode: "files",
      query: "src/App.vue",
      line: 120,
    });
    expect(parseQuickOpenQuery("bridge")).toEqual({ mode: "files", query: "bridge", line: null });
  });

  it("scores fuzzy matches with filename priority", () => {
    const exact = scoreFuzzyMatch("files.ts", "src/lib/files.ts");
    const loose = scoreFuzzyMatch("files.ts", "src/features/i/l/e/s/test.ts");
    expect(exact).not.toBeNull();
    expect(loose).not.toBeNull();
    expect(exact!).toBeGreaterThan(loose!);
    expect(scoreFuzzyMatch("xyz", "src/App.vue")).toBeNull();
  });

  it("finds case-insensitive line matches with accurate highlight offsets", () => {
    const matches = searchTextLines("first line\n  const readBinary = true;\nthird", "readbinary");
    expect(matches).toHaveLength(1);
    expect(matches[0]).toMatchObject({
      line: 2,
      column: 9,
      preview: "const readBinary = true;",
      matchStart: 6,
      matchEnd: 16,
    });
  });
});
