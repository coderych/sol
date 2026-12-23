import { describe, expect, it } from "vite-plus/test";
import {
  filterLanguages,
  highlightCodeBlock,
  languageDisplayLabel,
  resolveLanguageOption,
  tokenizeCodeBlock,
} from "../languages.js";

describe("languages registry & highlighter", () => {
  it("resolves aliases and display labels accurately", () => {
    expect(resolveLanguageOption("tsx")?.id).toBe("ts");
    expect(resolveLanguageOption("py3")?.id).toBe("python");
    expect(resolveLanguageOption("rs")?.id).toBe("rust");
    expect(languageDisplayLabel("ts")).toBe("TypeScript");
    expect(languageDisplayLabel("")).toBe("纯文本");
    expect(languageDisplayLabel("custom-dsl")).toBe("custom-dsl");
  });

  it("filters languages by id, label, and alias", () => {
    expect(filterLanguages("py").some((l) => l.id === "python")).toBe(true);
    expect(filterLanguages("shell").some((l) => l.id === "bash")).toBe(true);
    expect(filterLanguages("纯文本")[0]?.id).toBe("");
  });

  it("highlights multi-line block comments, Python, SQL, and Diff", () => {
    const js = "/* multi\nline */\nconst x = 42;";
    const jsTokens = tokenizeCodeBlock(js, "ts").map((t) => [js.slice(t.from, t.to), t.className]);
    expect(jsTokens).toContainEqual(["/* multi\nline */", "c-comment"]);
    expect(jsTokens).toContainEqual(["const", "c-keyword"]);
    expect(jsTokens).toContainEqual(["42", "c-number"]);

    const py = "@cache\ndef fib(n):\n  return None";
    const pyTokens = tokenizeCodeBlock(py, "python").map((t) => [
      py.slice(t.from, t.to),
      t.className,
    ]);
    expect(pyTokens).toContainEqual(["@cache", "c-attr"]);
    expect(pyTokens).toContainEqual(["def", "c-keyword"]);
    expect(pyTokens).toContainEqual(["None", "c-literal"]);

    const sql = "SELECT id FROM users WHERE active = TRUE;";
    const sqlTokens = tokenizeCodeBlock(sql, "sql").map((t) => [
      sql.slice(t.from, t.to),
      t.className,
    ]);
    expect(sqlTokens).toContainEqual(["SELECT", "c-keyword"]);
    expect(sqlTokens).toContainEqual(["TRUE", "c-literal"]);

    const diffHtml = highlightCodeBlock("+added\n-removed", "diff");
    expect(diffHtml).toContain('class="c-string">+added</span>');
    expect(diffHtml).toContain('class="c-tag">-removed</span>');
  });

  it("escapes HTML safely when highlighting unknown or html languages", () => {
    const html = highlightCodeBlock("<script>x</script>", "unknown");
    expect(html).toBe("&lt;script&gt;x&lt;/script&gt;");
  });
});
