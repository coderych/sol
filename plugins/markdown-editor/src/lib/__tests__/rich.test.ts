// @vitest-environment happy-dom
import { describe, expect, it } from "vite-plus/test";
import { isRichKind, serializeRichBlock, serializeTable } from "../rich.js";

function serialize(html: string): string {
  const root = document.createElement("div");
  root.innerHTML = html;
  return serializeRichBlock(root);
}

describe("serializeRichBlock", () => {
  it("还原行内格式", () => {
    expect(
      serialize(
        '<p>这是 <strong>粗体</strong> 与 <em>斜体</em>、<code>code</code>、<a href="https://example.com">链接</a></p>',
      ),
    ).toBe("这是 **粗体** 与 *斜体*、`code`、[链接](https://example.com)");
  });

  it("把浏览器插入的多个块还原成段落", () => {
    expect(serialize("<p>第一段</p><div>第二段</div>")).toBe("第一段\n\n第二段");
  });

  it("标题与正文保持空行分隔", () => {
    expect(serialize("<h2>标题</h2><p>正文</p>")).toBe("## 标题\n\n正文");
  });

  it("还原任务列表与嵌套列表", () => {
    expect(
      serialize(
        '<ul><li class="sol-task-item"><span class="sol-task-box"></span> 待办</li>' +
          '<li class="sol-task-item"><span class="sol-task-box is-checked"></span> 完成</li>' +
          "<li>普通<ul><li>嵌套</li></ul></li></ul>",
      ),
    ).toBe("- [ ] 待办\n- [x] 完成\n- 普通\n  - 嵌套");
  });

  it("还原引用与代码块语言", () => {
    expect(serialize("<blockquote><p>引用一</p><p>引用二</p></blockquote>")).toBe(
      "> 引用一\n>\n> 引用二",
    );
    expect(serialize('<pre><code class="language-ts">const a = 1;</code></pre>')).toBe(
      "```ts\nconst a = 1;\n```",
    );
  });

  it("保留本地图片占位与硬换行", () => {
    expect(
      serialize(
        '<p><span class="sol-image-missing" data-src="images/a.png" data-alt="封面">图片：封面</span></p>',
      ),
    ).toBe("![封面](images/a.png)");
    expect(serialize("<div>上一行<br>下一行</div>")).toBe("上一行  \n下一行");
  });

  it("转义反引号，避免把普通文字变成代码", () => {
    expect(serialize("<p>输入 `code` 反引号</p>")).toBe("输入 \\`code\\` 反引号");
  });
});

describe("isRichKind", () => {
  it("代码、表格、HTML 与分割线仍编辑源码", () => {
    expect(isRichKind("paragraph")).toBe(true);
    expect(isRichKind("list")).toBe(true);
    expect(isRichKind("code")).toBe(false);
    expect(isRichKind("table")).toBe(false);
    expect(isRichKind("html")).toBe(false);
    expect(isRichKind("hr")).toBe(false);
  });
});

describe("serializeTable", () => {
  it("还原表头、对齐与单元格行内格式", () => {
    const root = document.createElement("div");
    root.innerHTML =
      '<table><thead><tr><th style="text-align:left">能力</th><th style="text-align:center">状态</th></tr></thead>' +
      "<tbody><tr><td><strong>表格</strong></td><td>完成 | 草稿</td></tr></tbody></table>";
    const table = root.querySelector("table")!;
    expect(serializeTable(table)).toBe(
      "| 能力 | 状态 |\n| :--- | :---: |\n| **表格** | 完成 \\| 草稿 |",
    );
  });

  it("缺省对齐输出 ---，并补齐列数", () => {
    const root = document.createElement("div");
    root.innerHTML =
      "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td></tr></tbody></table>";
    const table = root.querySelector("table")!;
    expect(serializeTable(table)).toBe("| a | b |\n| --- | --- |\n| 1 |  |");
  });
});
