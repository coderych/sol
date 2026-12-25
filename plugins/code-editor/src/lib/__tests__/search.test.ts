import { describe, expect, it } from "vite-plus/test";
import {
  parseQuickOpenQuery,
  replaceAllText,
  replaceSingleTextMatch,
  scoreFuzzyMatch,
  searchTextLines,
} from "../search.js";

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

  it("supports caseSensitive, wholeWord, regexp search and replace", () => {
    const src = "foo bar fooBar Foo\nfoo_1 foo";
    expect(searchTextLines(src, "foo", 40, { caseSensitive: true, wholeWord: true })).toHaveLength(
      2,
    );
    const replaced = replaceAllText(src, "foo", "$&baz", {
      caseSensitive: true,
      wholeWord: true,
    });
    expect(replaced).toEqual({
      text: "$&baz bar fooBar Foo\nfoo_1 $&baz",
      count: 2,
      invalid: false,
    });

    const regexReplaced = replaceAllText("v1 v22", "v(\\d+)", "rev-$1", { regexp: true });
    expect(regexReplaced).toEqual({ text: "rev-1 rev-22", count: 2, invalid: false });

    const bad = replaceAllText("abc", "[", "x", { regexp: true });
    expect(bad.invalid).toBe(true);
    expect(bad.count).toBe(0);

    const single = replaceSingleTextMatch("alpha beta alpha", 11, 16, "alpha", "gamma");
    expect(single).toEqual({ text: "alpha beta gamma", replaced: true });
  });
});
