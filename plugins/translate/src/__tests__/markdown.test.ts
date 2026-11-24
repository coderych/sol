import { describe, expect, it } from "vite-plus/test";
import { renderMarkdown } from "../lib/markdown.js";

describe("renderMarkdown", () => {
  it("renders headings, lists, emphasis and inline code", () => {
    const html = renderMarkdown("### 原因\n\n- **类型错误**：变量未定义\n- 修复 `foo()` 调用\n");
    expect(html).toContain("<h3>原因</h3>");
    expect(html).toContain("<strong>类型错误</strong>");
    expect(html).toContain("<code>foo()</code>");
    expect(html).toContain("<ul>");
    expect(html).toContain("<li>");
  });

  it("renders fenced code blocks and tables", () => {
    expect(renderMarkdown("```ts\nconst a = 1;\n```\n")).toContain(
      '<pre><code class="language-ts">',
    );
    const table = renderMarkdown("| 位置 | 修改 |\n| --- | --- |\n| a.ts | 补默认值 |\n");
    expect(table).toContain("<table>");
    expect(table).toContain("<th>位置</th>");
    expect(table).toContain("<td>a.ts</td>");
  });

  it("escapes raw html from the model", () => {
    const html = renderMarkdown('<script>alert("x")</script>\n\n<img src=x onerror="alert(1)">\n');
    expect(html).not.toContain("<script>");
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;script&gt;");
  });

  it("marks external links safe", () => {
    const html = renderMarkdown("[参考](https://example.com/docs)");
    expect(html).toContain('href="https://example.com/docs"');
    expect(html).toContain('target="_blank"');
    expect(html).toContain('rel="noreferrer noopener"');
  });
});
