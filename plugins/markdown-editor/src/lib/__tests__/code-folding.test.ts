import { describe, expect, it } from "vite-plus/test";
import {
  collapsedCodePreview,
  computeAutoIndent,
  countCodeLines,
  hasDoubleTrailingBlankLines,
  indentCodeSelection,
} from "../code-folding.js";

describe("code-folding & code editing helpers", () => {
  it("computes auto-indent matching leading whitespace and opening delimiters", () => {
    expect(computeAutoIndent("const a = 1;")).toBe("");
    expect(computeAutoIndent("  const a = 1;")).toBe("  ");
    expect(computeAutoIndent("  if (ok) {")).toBe("    ");
    expect(computeAutoIndent("def foo():")).toBe("  ");
    expect(computeAutoIndent("line1\n    items = [")).toBe("      ");
  });

  it("indents and unindents single and multi-line code selections", () => {
    const single = indentCodeSelection("foo()", 0, 0, false);
    expect(single).toEqual({ text: "  foo()", from: 2, to: 2 });

    const multi = indentCodeSelection("a\nb\nc", 0, 3, false);
    expect(multi.text).toBe("  a\n  b\nc");
    expect(multi.from).toBe(2);
    expect(multi.to).toBe(7);

    const unindented = indentCodeSelection("  a\n  b\nc", 2, 7, true);
    expect(unindented.text).toBe("a\nb\nc");
    expect(unindented.from).toBe(0);
    expect(unindented.to).toBe(3);

    const singleUnindent = indentCodeSelection("  hello", 4, 4, true);
    expect(singleUnindent).toEqual({ text: "hello", from: 2, to: 2 });
  });

  it("counts lines and produces collapsed code previews", () => {
    expect(countCodeLines("")).toBe(1);
    expect(countCodeLines("a")).toBe(1);
    expect(countCodeLines("a\nb\nc")).toBe(3);

    expect(collapsedCodePreview("")).toBe("空代码块");
    expect(collapsedCodePreview("\n   \n  const x = 1;\n  return x;")).toBe("const x = 1;");
    expect(collapsedCodePreview("a".repeat(100), 20)).toBe(`${"a".repeat(19)}…`);
  });

  it("detects double trailing blank lines for triple-Enter exit", () => {
    expect(hasDoubleTrailingBlankLines("const x = 1;\n\n", 14)).toBe(true);
    expect(hasDoubleTrailingBlankLines("const x = 1;\n\n", 10)).toBe(false);
    expect(hasDoubleTrailingBlankLines("const x = 1;\n", 13)).toBe(false);
  });
});
