import { describe, expect, it } from "vite-plus/test";
import { Schema } from "@milkdown/kit/prose/model";
import { EditorState, TextSelection, type Transaction } from "@milkdown/kit/prose/state";
import {
  adjustHeadingLevel,
  clearInlineFormatting,
  deleteBlockAt,
  duplicateBlockAt,
  handleSmartBackspace,
  handleSmartEnter,
  handleSmartTab,
  moveTopLevelBlock,
  toggleHeadingLevel,
} from "../marktext-rules.js";
import { isHorizontalRuleLine, parseCodeFenceLine, parseQuickTableHeader } from "../typora.js";

const schema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "inline*" },
    heading: {
      group: "block",
      content: "inline*",
      attrs: { level: { default: 1 } },
    },
    blockquote: { group: "block", content: "block+" },
    code_block: {
      group: "block",
      content: "text*",
      code: true,
      marks: "",
      attrs: { language: { default: "" } },
    },
    hr: { group: "block" },
    bullet_list: { group: "block", content: "list_item+" },
    list_item: {
      content: "paragraph block*",
      attrs: { checked: { default: null } },
    },
    table: {
      group: "block",
      content: "table_header_row table_row*",
      tableRole: "table",
    },
    table_header_row: {
      content: "table_header+",
      tableRole: "row",
    },
    table_row: {
      content: "table_cell+",
      tableRole: "row",
    },
    table_header: {
      content: "paragraph+",
      tableRole: "header_cell",
      attrs: {
        alignment: { default: null },
        colspan: { default: 1 },
        rowspan: { default: 1 },
        colwidth: { default: null },
      },
    },
    table_cell: {
      content: "paragraph+",
      tableRole: "cell",
      attrs: {
        alignment: { default: null },
        colspan: { default: 1 },
        rowspan: { default: 1 },
        colwidth: { default: null },
      },
    },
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

function runCommand(
  state: EditorState,
  command: (s: EditorState, dispatch?: (tr: Transaction) => void) => boolean,
): EditorState | null {
  let next: EditorState | null = null;
  const handled = command(state, (tr) => {
    next = state.apply(tr);
  });
  return handled ? next : null;
}

describe("marktext line parsers", () => {
  it("parses code fence lines including symbols and uppercase", () => {
    expect(parseCodeFenceLine("```ts")).toEqual({ language: "ts" });
    expect(parseCodeFenceLine("```c++")).toEqual({ language: "c++" });
    expect(parseCodeFenceLine("~~~python3")).toEqual({ language: "python3" });
    expect(parseCodeFenceLine("```")).toEqual({ language: "" });
    expect(parseCodeFenceLine("hello")).toBeNull();
  });

  it("parses quick table header lines and hr lines", () => {
    expect(parseQuickTableHeader("| 姓名 | 角色 | 状态 |")).toEqual(["姓名", "角色", "状态"]);
    expect(parseQuickTableHeader("| --- | --- |")).toBeNull();
    expect(parseQuickTableHeader("普通文本")).toBeNull();
    expect(isHorizontalRuleLine("---")).toBe(true);
    expect(isHorizontalRuleLine("***")).toBe(true);
    expect(isHorizontalRuleLine("--")).toBe(false);
  });
});

describe("marktext core editing commands", () => {
  it("converts ```lang + Enter into a fenced code_block", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.paragraph!.create(null, schema.text("```c++")),
    ]);
    const state = EditorState.create({
      doc,
      selection: TextSelection.create(doc, 7),
    });
    const next = runCommand(state, handleSmartEnter);
    expect(next).not.toBeNull();
    expect(next!.doc.firstChild!.type.name).toBe("code_block");
    expect(next!.doc.firstChild!.attrs.language).toBe("c++");
  });

  it("converts | col1 | col2 | + Enter into a GFM table", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.paragraph!.create(null, schema.text("| 名称 | 说明 |")),
    ]);
    const state = EditorState.create({
      doc,
      selection: TextSelection.create(doc, 12),
    });
    const next = runCommand(state, handleSmartEnter);
    expect(next).not.toBeNull();
    expect(next!.doc.firstChild!.type.name).toBe("table");
    expect(next!.doc.firstChild!.childCount).toBe(2);
    expect(next!.doc.firstChild!.firstChild!.textContent).toBe("名称说明");
  });

  it("downgrades headings step-by-step on Backspace at offset 0", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.heading!.create({ level: 3 }, schema.text("标题")),
    ]);
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 1) });
    const s2 = runCommand(s1, handleSmartBackspace)!;
    expect(s2.doc.firstChild!.type.name).toBe("heading");
    expect(s2.doc.firstChild!.attrs.level).toBe(2);

    const s3 = runCommand(s2, handleSmartBackspace)!;
    expect(s3.doc.firstChild!.attrs.level).toBe(1);

    const s4 = runCommand(s3, handleSmartBackspace)!;
    expect(s4.doc.firstChild!.type.name).toBe("paragraph");
    expect(s4.doc.firstChild!.textContent).toBe("标题");
  });

  it("auto-indents inside code blocks and exits on triple Enter", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.code_block!.create({ language: "ts" }, schema.text("if (ok) {")),
    ]);
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 10) });
    const s2 = runCommand(s1, handleSmartEnter)!;
    expect(s2.doc.firstChild!.textContent).toBe("if (ok) {\n  ");

    const exitDoc = schema.nodes.doc!.create(null, [
      schema.nodes.code_block!.create({ language: "ts" }, schema.text("const a = 1;\n\n")),
    ]);
    const s3 = EditorState.create({
      doc: exitDoc,
      selection: TextSelection.create(exitDoc, 15),
    });
    const s4 = runCommand(s3, handleSmartEnter)!;
    expect(s4.doc.childCount).toBe(2);
    expect(s4.doc.child(0).textContent).toBe("const a = 1;");
    expect(s4.doc.child(1).type.name).toBe("paragraph");
  });

  it("indents and unindents multi-line code selections via Tab / Shift+Tab", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.code_block!.create({ language: "js" }, schema.text("line1\nline2")),
    ]);
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 1, 12) });
    const s2 = runCommand(s1, handleSmartTab(false))!;
    expect(s2.doc.firstChild!.textContent).toBe("  line1\n  line2");

    const s3 = runCommand(s2, handleSmartTab(true))!;
    expect(s3.doc.firstChild!.textContent).toBe("line1\nline2");
  });

  it("steps down task list item -> bullet item -> paragraph on Backspace", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.bullet_list!.create(null, [
        schema.nodes.list_item!.create(
          { checked: false },
          schema.nodes.paragraph!.create(null, schema.text("待办")),
        ),
      ]),
    ]);
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 3) });
    const s2 = runCommand(s1, handleSmartBackspace)!;
    expect(s2.doc.firstChild!.type.name).toBe("bullet_list");
    expect(s2.doc.firstChild!.firstChild!.attrs.checked).toBeNull();

    const s3 = runCommand(s2, handleSmartBackspace)!;
    expect(s3.doc.firstChild!.type.name).toBe("paragraph");
    expect(s3.doc.firstChild!.textContent).toBe("待办");
  });

  it("unwraps an inline mark when pressing Backspace at its opening boundary", () => {
    const strong = schema.marks.strong!.create();
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.paragraph!.create(null, [schema.text("普通 "), schema.text("加粗", [strong])]),
    ]);
    // "普通 "(1..4), "加粗"(4..6)
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 4) });
    const s2 = runCommand(s1, handleSmartBackspace)!;
    expect(s2.doc.textContent).toBe("普通 加粗");
    expect(s2.doc.rangeHasMark(1, s2.doc.content.size, schema.marks.strong!)).toBe(false);
  });

  it("supports moving, duplicating, deleting blocks and toggling headings", () => {
    const doc = schema.nodes.doc!.create(null, [
      schema.nodes.paragraph!.create(null, schema.text("第一段")),
      schema.nodes.paragraph!.create(null, schema.text("第二段")),
    ]);
    const s1 = EditorState.create({ doc, selection: TextSelection.create(doc, 2) });
    const moved = runCommand(s1, moveTopLevelBlock(1))!;
    expect(moved.doc.child(0).textContent).toBe("第二段");
    expect(moved.doc.child(1).textContent).toBe("第一段");

    const dup = runCommand(moved, duplicateBlockAt())!;
    expect(dup.doc.childCount).toBe(3);
    expect(dup.doc.child(2).textContent).toBe("第一段");

    const del = runCommand(dup, deleteBlockAt())!;
    expect(del.doc.childCount).toBe(2);

    const h2 = runCommand(s1, toggleHeadingLevel(2))!;
    expect(h2.doc.firstChild!.type.name).toBe("heading");
    expect(h2.doc.firstChild!.attrs.level).toBe(2);

    const toggledBack = runCommand(h2, toggleHeadingLevel(2))!;
    expect(toggledBack.doc.firstChild!.type.name).toBe("paragraph");

    const up = runCommand(h2, adjustHeadingLevel(1))!;
    expect(up.doc.firstChild!.attrs.level).toBe(3);

    const boldDoc = schema.nodes.doc!.create(null, [
      schema.nodes.paragraph!.create(null, [schema.text("加粗", [schema.marks.strong!.create()])]),
    ]);
    const cleared = runCommand(
      EditorState.create({ doc: boldDoc, selection: TextSelection.create(boldDoc, 1, 3) }),
      clearInlineFormatting(),
    )!;
    expect(cleared.doc.rangeHasMark(1, 3, schema.marks.strong!)).toBe(false);
  });
});
