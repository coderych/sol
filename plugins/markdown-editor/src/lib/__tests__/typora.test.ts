import { describe, expect, it } from "vite-plus/test";
import { Schema } from "@milkdown/kit/prose/model";
import {
  extractSlashTrigger,
  findActiveMarkContext,
  markDelimiters,
  tokenizeCodeBlock,
} from "../typora.js";

const testSchema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "inline*" },
    heading: { group: "block", content: "inline*", attrs: { level: { default: 1 } } },
    hardbreak: { inline: true, group: "inline", selectable: false },
    code_block: { group: "block", content: "text*", code: true, marks: "" },
    text: { group: "inline" },
  },
  marks: {
    strong: {},
    emphasis: {},
    strike_through: {},
    inlineCode: {},
    link: { attrs: { href: { default: "" }, title: { default: null } } },
  },
});

describe("typora helpers", () => {
  it("maps inline marks to Markdown delimiters", () => {
    expect(markDelimiters(testSchema.marks.strong!.create())).toEqual({ open: "**", close: "**" });
    expect(markDelimiters(testSchema.marks.emphasis!.create())).toEqual({ open: "*", close: "*" });
    expect(markDelimiters(testSchema.marks.strike_through!.create())).toEqual({
      open: "~~",
      close: "~~",
    });
    expect(markDelimiters(testSchema.marks.inlineCode!.create())).toEqual({
      open: "`",
      close: "`",
    });
    expect(markDelimiters(testSchema.marks.link!.create({ href: "https://sol.dev" }))).toEqual({
      open: "[",
      close: "](https://sol.dev)",
    });
    expect(
      markDelimiters(testSchema.marks.link!.create({ href: "https://sol.dev", title: "Sol" })),
    ).toEqual({ open: "[", close: '](https://sol.dev "Sol")' });
  });

  it("finds active mark span inside and on mark boundaries", () => {
    const strong = testSchema.marks.strong!.create();
    const paragraph = testSchema.nodes.paragraph!.create(null, [
      testSchema.text("前面"),
      testSchema.text("加粗", [strong]),
      testSchema.text("后面"),
    ]);
    // paragraph content starts at pos 1: "前面"(1..3), "加粗"(3..5), "后面"(5..7)
    expect(findActiveMarkContext(paragraph, 2, 1)).toBeNull();
    expect(findActiveMarkContext(paragraph, 6, 1)).toBeNull();

    const inside = findActiveMarkContext(paragraph, 4, 1);
    expect(inside).not.toBeNull();
    expect(inside!.outerFrom).toBe(3);
    expect(inside!.outerTo).toBe(5);
    expect(inside!.spans.map((s) => `${s.open}|${s.close}`)).toEqual(["**|**"]);

    // 紧贴左边界或右边界时也应展开
    expect(findActiveMarkContext(paragraph, 3, 1)?.outerFrom).toBe(3);
    expect(findActiveMarkContext(paragraph, 5, 1)?.outerTo).toBe(5);
  });

  it("orders nested marks from outermost to innermost", () => {
    const strong = testSchema.marks.strong!.create();
    const em = testSchema.marks.emphasis!.create();
    const paragraph = testSchema.nodes.paragraph!.create(null, [
      testSchema.text("粗", [strong]),
      testSchema.text("斜", [strong, em]),
      testSchema.text("体", [strong]),
    ]);
    // "粗"(1..2), "斜"(2..3), "体"(3..4)
    const ctx = findActiveMarkContext(paragraph, 2, 1);
    // 边界 2 优先命中左侧 "粗"(strong)
    expect(ctx?.spans.map((s) => s.mark.type.name)).toEqual(["strong"]);
    expect(ctx?.outerFrom).toBe(1);
    expect(ctx?.outerTo).toBe(4);

    // 严格落在合并双标记文本上：改用两字文本 "斜体"
    const p2 = testSchema.nodes.paragraph!.create(null, [
      testSchema.text("粗", [strong]),
      testSchema.text("斜体", [strong, em]),
      testSchema.text("末", [strong]),
    ]);
    const nested = findActiveMarkContext(p2, 3, 1);
    expect(nested?.spans.map((s) => s.mark.type.name)).toEqual(["strong", "emphasis"]);
    expect(nested?.spans[0]).toMatchObject({ from: 1, to: 5 });
    expect(nested?.spans[1]).toMatchObject({ from: 2, to: 4 });
    expect(nested?.outerFrom).toBe(1);
    expect(nested?.outerTo).toBe(5);
  });

  it("ignores code blocks for inline mark reveal", () => {
    const code = testSchema.nodes.code_block!.create(null, testSchema.text("const x = 1;"));
    expect(findActiveMarkContext(code, 3, 1)).toBeNull();
  });

  it("tokenizes multi-line code blocks with accurate offsets", () => {
    const src = 'const answer = 42;\n// comment\nconst s = "hi";';
    const tokens = tokenizeCodeBlock(src, "js");
    const byText = tokens.map((t) => [src.slice(t.from, t.to), t.className]);
    expect(byText).toContainEqual(["const", "c-keyword"]);
    expect(byText).toContainEqual(["42", "c-number"]);
    expect(byText).toContainEqual(["// comment", "c-comment"]);
    expect(byText).toContainEqual(['"hi"', "c-string"]);
    expect(tokenizeCodeBlock(src, "unknown-lang")).toEqual([]);
  });

  it("extracts `/` quick-insert triggers on empty lines, line starts with trailing text, zero-width spaces, and after hardbreaks", () => {
    const emptySlash = testSchema.nodes.paragraph!.create(null, testSchema.text("/"));
    expect(extractSlashTrigger(emptySlash, 2, 1)).toEqual({
      from: 1,
      to: 2,
      query: "",
      hardbreakBeforePos: null,
    });

    // 开头输入 `/` 时后面已有正文也应弹出菜单，仅替换 `/`
    const beforeText = testSchema.nodes.paragraph!.create(null, testSchema.text("/现有内容"));
    expect(extractSlashTrigger(beforeText, 2, 1)).toEqual({
      from: 1,
      to: 2,
      query: "",
      hardbreakBeforePos: null,
    });

    // 含零宽字符的空行输入 `/h2`
    const zwsp = testSchema.nodes.paragraph!.create(null, testSchema.text("\u200B/h2"));
    expect(extractSlashTrigger(zwsp, 5, 1)).toEqual({
      from: 2,
      to: 5,
      query: "h2",
      hardbreakBeforePos: null,
    });

    // hardbreak 后的新行输入 `/code`
    const afterHb = testSchema.nodes.paragraph!.create(null, [
      testSchema.text("第一行"),
      testSchema.nodes.hardbreak!.create(),
      testSchema.text("/code"),
    ]);
    // "第一行"(1..4), hardbreak(4..5), "/code"(5..10)
    expect(extractSlashTrigger(afterHb, 10, 1)).toEqual({
      from: 5,
      to: 10,
      query: "code",
      hardbreakBeforePos: 4,
    });

    // 行中普通路径不应误触
    const midPath = testSchema.nodes.paragraph!.create(null, testSchema.text("http://a/b"));
    expect(extractSlashTrigger(midPath, 11, 1)).toBeNull();
  });
});
