import { describe, expect, it } from "vite-plus/test";
import {
  createNodes,
  documentStats,
  isDocumentFile,
  isVisibleEntry,
  joinDisplayPath,
  joinRelativePath,
  lineStartOffset,
  normalizeNewFileName,
  offsetToPosition,
  pathSeparator,
  resolveRelativePath,
  sortNodes,
} from "../workspace.js";

describe("isDocumentFile", () => {
  it("只接受 Markdown 扩展名，忽略大小写", () => {
    expect(isDocumentFile("笔记.md")).toBe(true);
    expect(isDocumentFile("README.MARKDOWN")).toBe(true);
    expect(isDocumentFile("guide.mdx")).toBe(true);
    expect(isDocumentFile("data.json")).toBe(false);
    expect(isDocumentFile("script.ts")).toBe(false);
    expect(isDocumentFile("notes.txt")).toBe(false);
  });

  it("拒绝图片、无扩展名与隐藏文件", () => {
    expect(isDocumentFile("cover.png")).toBe(false);
    expect(isDocumentFile("archive.zip")).toBe(false);
    expect(isDocumentFile("LICENSE")).toBe(false);
    expect(isDocumentFile(".gitignore")).toBe(false);
    expect(isDocumentFile("trailing.")).toBe(false);
  });
});

describe("isVisibleEntry", () => {
  it("只显示非隐藏目录与 Markdown 文件", () => {
    expect(isVisibleEntry({ name: "docs", kind: "directory" })).toBe(true);
    expect(isVisibleEntry({ name: ".git", kind: "directory" })).toBe(false);
    expect(isVisibleEntry({ name: "a.md", kind: "file" })).toBe(true);
    expect(isVisibleEntry({ name: "a.txt", kind: "file" })).toBe(false);
    expect(isVisibleEntry({ name: "a.png", kind: "file" })).toBe(false);
    expect(isVisibleEntry({ name: ".env", kind: "file" })).toBe(false);
  });
});

describe("路径拼接", () => {
  it("根目录下直接使用文件名", () => {
    expect(joinRelativePath("", "a.md")).toBe("a.md");
    expect(joinRelativePath("docs", "a.md")).toBe("docs/a.md");
    expect(joinRelativePath("docs/notes", "a.md")).toBe("docs/notes/a.md");
  });

  it("按展示路径推断分隔符并去掉多余尾部分隔符", () => {
    expect(pathSeparator("C:\\Users\\notes")).toBe("\\");
    expect(pathSeparator("/home/notes")).toBe("/");
    expect(joinDisplayPath("C:\\Users\\notes\\", "docs/a.md", "\\")).toBe(
      "C:\\Users\\notes\\docs/a.md",
    );
    expect(joinDisplayPath("/home/notes", "", "/")).toBe("/home/notes");
  });
});

describe("createNodes", () => {
  it("保留宿主顺序并补上相对路径与目录初始状态", () => {
    const nodes = createNodes(
      [
        { name: "docs", kind: "directory" },
        { name: "a.md", kind: "file", size: 12 },
      ],
      "notes",
    );
    expect(nodes).toHaveLength(2);
    expect(nodes[0]).toMatchObject({
      kind: "directory",
      path: "notes/docs",
      children: null,
      expanded: false,
      loading: false,
    });
    expect(nodes[1]).toMatchObject({ kind: "file", path: "notes/a.md", size: 12 });
  });
});

describe("sortNodes", () => {
  it("目录优先，名称按忽略大小写的自然序排列", () => {
    const nodes = createNodes(
      [
        { name: "b.md", kind: "file" },
        { name: "folder", kind: "directory" },
        { name: "A.md", kind: "file" },
        { name: "note2.md", kind: "file" },
        { name: "note10.md", kind: "file" },
      ],
      "",
    );
    expect(sortNodes(nodes).map((node) => node.name)).toEqual([
      "folder",
      "A.md",
      "b.md",
      "note2.md",
      "note10.md",
    ]);
  });
});

describe("documentStats", () => {
  it("中文按字计，英文按词计，并统计行数与非空白字符", () => {
    expect(documentStats("")).toEqual({ lines: 1, words: 0, characters: 0 });
    expect(documentStats("中文 hello world")).toEqual({ lines: 1, words: 4, characters: 12 });
    expect(documentStats("第一行\n\n第三行")).toEqual({ lines: 3, words: 6, characters: 6 });
  });

  it("剥离大体积内联 base64 图片数据，不计入字数也不拖慢统计", () => {
    const bigBase64 = "A".repeat(20000);
    const stats = documentStats(`标题\n\n![](data:image/png;base64,${bigBase64})\n\n正文`);
    expect(stats.words).toBe(4);
    expect(stats.lines).toBe(5);
  });
});

describe("normalizeNewFileName", () => {
  it("补全缺失的 Markdown 扩展名", () => {
    expect(normalizeNewFileName("  新笔记 ")).toBe("新笔记.md");
    expect(normalizeNewFileName("notes.md")).toBe("notes.md");
    expect(normalizeNewFileName("v1.2")).toBe("v1.2.md");
    expect(normalizeNewFileName("notes.txt")).toBe("notes.txt.md");
  });

  it("拒绝空值、路径分隔符与越级写法", () => {
    expect(normalizeNewFileName("")).toBeNull();
    expect(normalizeNewFileName("   ")).toBeNull();
    expect(normalizeNewFileName(".")).toBeNull();
    expect(normalizeNewFileName("..")).toBeNull();
    expect(normalizeNewFileName("docs/a.md")).toBeNull();
    expect(normalizeNewFileName("docs\\a.md")).toBeNull();
  });
});

describe("resolveRelativePath", () => {
  it("解析同目录、子目录与父目录链接", () => {
    expect(resolveRelativePath("", "a.md")).toBe("a.md");
    expect(resolveRelativePath("docs", "./guide.md")).toBe("docs/guide.md");
    expect(resolveRelativePath("docs/sub", "../a.md")).toBe("docs/a.md");
    expect(resolveRelativePath("docs", "sub/b.md#part")).toBe("docs/sub/b.md");
    expect(resolveRelativePath("docs", "my%20note.md")).toBe("docs/my note.md");
  });

  it("拒绝协议、绝对路径、越级与空链接", () => {
    expect(resolveRelativePath("", "https://example.com/a.md")).toBeNull();
    expect(resolveRelativePath("", "/etc/passwd")).toBeNull();
    expect(resolveRelativePath("", "../a.md")).toBeNull();
    expect(resolveRelativePath("", "")).toBeNull();
    expect(resolveRelativePath("", "#only-anchor")).toBeNull();
  });
});

describe("行列换算", () => {
  it("在行号与偏移之间往返", () => {
    const text = "alpha\nbeta\ngamma";
    expect(lineStartOffset(text, 0)).toBe(0);
    expect(lineStartOffset(text, 1)).toBe(6);
    expect(lineStartOffset(text, 2)).toBe(11);
    expect(lineStartOffset(text, 9)).toBe(text.length);
    expect(offsetToPosition(text, 0)).toEqual({ line: 1, column: 1 });
    expect(offsetToPosition(text, 7)).toEqual({ line: 2, column: 2 });
    expect(offsetToPosition(text, text.length)).toEqual({ line: 3, column: 6 });
  });
});
