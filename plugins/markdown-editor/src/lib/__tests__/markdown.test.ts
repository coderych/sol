import { describe, expect, it } from "vite-plus/test";
import {
  MARKDOWN_MATCH_PATTERN,
  extractOutline,
  looksLikeMarkdown,
  renderMarkdown,
  replaceBlockSource,
  splitBlocks,
} from "../markdown.js";
import manifest from "../../../sol.plugin.json";

describe("renderMarkdown", () => {
  it("渲染标题并写入源码行号，便于大纲定位", () => {
    const html = renderMarkdown("# 标题\n\n正文");
    expect(html).toContain('<h1 data-line="0">标题</h1>');
    expect(html).toContain("正文");
  });

  it("转义原始 HTML，避免笔记里的标签被当作页面结构", () => {
    const html = renderMarkdown("<script>alert(1)</script>");
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toContain("<script>");
  });

  it("把列表项开头的方括号转成复选框", () => {
    const html = renderMarkdown("- [ ] 待办\n- [x] 完成\n- 普通项");
    expect(html).toContain("sol-task-box");
    expect(html).toContain("is-checked");
    expect(html).toContain("待办");
    expect(html).toContain("完成");
    expect(html).toContain("普通项");
    expect(html).not.toContain("[ ]");
  });

  it("非代码块里的方括号保持原样", () => {
    const html = renderMarkdown("这是一段 [x] 说明");
    expect(html).toContain("[x]");
    expect(html).not.toContain("sol-task-box");
  });

  it("本地图片渲染为占位，远程图片保留并懒加载", () => {
    const local = renderMarkdown("![封面](images/a.png)");
    expect(local).toContain("sol-image-missing");
    expect(local).toContain("封面");
    expect(local).not.toContain("<img");

    const remote = renderMarkdown("![封面](https://example.com/a.png)");
    expect(remote).toContain("<img");
    expect(remote).toContain('loading="lazy"');
  });

  it("外链带 target 与 rel", () => {
    const html = renderMarkdown("[链接](https://example.com)");
    expect(html).toContain('target="_blank"');
    expect(html).toContain("noopener");
  });

  it("代码块交给高亮回调，回调结果直接进入代码容器", () => {
    const html = renderMarkdown("```ts\nconst a = 1\n```", (code, language) => {
      return `<span class="c-keyword">${language}:${code}</span>`;
    });
    expect(html).toContain('class="sol-code"');
    expect(html).toContain('<span class="c-keyword">ts:const a = 1</span>');
  });

  it("没有高亮回调时输出转义后的代码", () => {
    const html = renderMarkdown("```html\n<div>\n```");
    expect(html).toContain("&lt;div&gt;");
    expect(html).not.toContain("<div>");
  });
});

describe("extractOutline", () => {
  it("提取标题层级、纯文本与行号", () => {
    const outline = extractOutline("# 一级\n\n## 二级 **粗体** `code`\n### 三级");
    expect(outline).toEqual([
      { level: 1, text: "一级", line: 0 },
      { level: 2, text: "二级 粗体 code", line: 2 },
      { level: 3, text: "三级", line: 3 },
    ]);
  });

  it("跳过围栏代码块中的井号行", () => {
    const outline = extractOutline("# 真标题\n\n```md\n# 代码里的注释\n```\n\n~~~\n## 也不算\n~~~");
    expect(outline.map((item) => item.text)).toEqual(["真标题"]);
  });

  it("没有标题时返回空数组", () => {
    expect(extractOutline("正文\n\n没有标题")).toEqual([]);
  });
});

describe("splitBlocks", () => {
  const document = [
    "# 标题",
    "",
    "第一段",
    "",
    "- 一",
    "- 二",
    "",
    "```ts",
    "const a = 1",
    "```",
    "",
    "| a | b |",
    "| --- | --- |",
    "| 1 | 2 |",
  ].join("\n");

  it("按顶层块切分并渲染，保留列表与代码块整体", () => {
    const blocks = splitBlocks(document, (code) => code);
    expect(blocks.map((block) => block.source)).toEqual([
      "# 标题",
      "第一段",
      "- 一\n- 二",
      "```ts\nconst a = 1\n```",
      "| a | b |\n| --- | --- |\n| 1 | 2 |",
    ]);
    expect(blocks.map((block) => block.start)).toEqual([0, 2, 4, 7, 11]);
    expect(blocks[0]?.html).toContain("<h1");
    expect(blocks[3]?.html).toContain("sol-code");
  });

  it("块范围不含尾随空行，改写列表时保留下方空行", () => {
    const source = "- 一\n- 二\n\n## 下一节";
    const blocks = splitBlocks(source);
    expect(blocks[0]?.source).toBe("- 一\n- 二");
    expect(blocks[1]?.start).toBe(3);
    const updated = replaceBlockSource(source, blocks[0]!, "- 一\n- 二\n- 三");
    expect(updated).toBe("- 一\n- 二\n- 三\n\n## 下一节");
  });

  it("空文档不产生块", () => {
    expect(splitBlocks("")).toEqual([]);
    expect(splitBlocks("   \n\n")).toEqual([]);
  });

  it("替换某块后其余行保持不变", () => {
    const blocks = splitBlocks(document);
    const target = blocks[1]!;
    const updated = replaceBlockSource(document, target, "改过的段落\n第二行");
    const next = splitBlocks(updated);
    expect(next[1]?.source).toBe("改过的段落\n第二行");
    expect(next[0]?.source).toBe("# 标题");
    expect(next[3]?.source).toContain("const a = 1");
  });

  it("清空块内容时整块被移除", () => {
    const blocks = splitBlocks(document);
    const updated = replaceBlockSource(document, blocks[1]!, "");
    const next = splitBlocks(updated);
    expect(next.map((block) => block.source)).not.toContain("第一段");
    expect(next[1]?.source).toBe("- 一\n- 二");
  });
});

describe("空块与待办项", () => {
  it("空标题保留行尾空格，才能持续识别为标题", () => {
    const blocks = splitBlocks("# ");
    expect(blocks[0]).toMatchObject({ kind: "heading", level: 1, source: "# " });
  });

  it("空待办项也渲染复选框，回车后可直接输入", () => {
    const blocks = splitBlocks("- [ ] ");
    expect(blocks[0]?.kind).toBe("list");
    expect(blocks[0]?.html).toContain("sol-task-box");
  });
});

describe("Markdown 正则匹配", () => {
  it("manifest 中的 text.regexp 与工具常量保持一致且满足长度限制", () => {
    const editorCommand = manifest.commands.find((cmd) => cmd.code === "editor");
    const textRule = editorCommand?.matches?.find(
      (rule): rule is { type: "text"; minLength: number; regexp: string; regexpFlags: string } =>
        rule.type === "text",
    );
    expect(textRule).toBeDefined();
    expect(textRule?.regexp).toBe(MARKDOWN_MATCH_PATTERN);
    expect(textRule?.regexp.length).toBeLessThanOrEqual(200);
    expect(textRule?.regexpFlags).toBe("m");
  });

  it("能匹配标题、代码块、引用、列表、待办、表格、链接、图片与加粗文本", () => {
    expect(looksLikeMarkdown("# 标题")).toBe(true);
    expect(looksLikeMarkdown("说明\n## 二级标题")).toBe(true);
    expect(looksLikeMarkdown("```ts\nconst a = 1;\n```")).toBe(true);
    expect(looksLikeMarkdown("> 引用内容")).toBe(true);
    expect(looksLikeMarkdown("- 列表项")).toBe(true);
    expect(looksLikeMarkdown("- [ ] 待办事项")).toBe(true);
    expect(looksLikeMarkdown("| 列1 | 列2 |\n| --- | --- |")).toBe(true);
    expect(looksLikeMarkdown("访问 [Sol](https://example.com)")).toBe(true);
    expect(looksLikeMarkdown("![配图](cover.png)")).toBe(true);
    expect(looksLikeMarkdown("这是一段**加粗**文本")).toBe(true);
  });

  it("不误匹配普通短句、网址、JSON 与数字", () => {
    expect(looksLikeMarkdown("hello world")).toBe(false);
    expect(looksLikeMarkdown("https://example.com")).toBe(false);
    expect(looksLikeMarkdown('{"name": "sol"}')).toBe(false);
    expect(looksLikeMarkdown("-123")).toBe(false);
    expect(looksLikeMarkdown("#tag")).toBe(false);
  });
});
