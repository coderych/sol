import { describe, expect, it } from "vite-plus/test";
import {
  buildLibraryTree,
  countNotes,
  expandedGroups,
  findNode,
  groupMarkerKey,
  isUnderGroup,
  isWithin,
  nextAvailableName,
  noteKey,
  noteTitle,
  normalizeNoteName,
  replaceGroupPrefix,
  reparentPath,
  validateEntryName,
} from "../notes.js";

describe("noteKey / groupMarkerKey", () => {
  it("根目录与分组下生成不同键", () => {
    expect(noteKey("", "周报")).toBe("notes/周报.md");
    expect(noteKey("工作/2026", "周报")).toBe("notes/工作/2026/周报.md");
    expect(noteKey("", "周报.md")).toBe("notes/周报.md");
    expect(groupMarkerKey("")).toBe("notes/.group");
    expect(groupMarkerKey("工作")).toBe("notes/工作/.group");
  });
});

describe("validateEntryName", () => {
  it("接受中文、空格与常见符号", () => {
    expect(validateEntryName("周报 2026-12")).toBeNull();
    expect(validateEntryName("设计稿 v1.2")).toBeNull();
  });

  it("拒绝空值、非法字符、点开头与保留名", () => {
    expect(validateEntryName("")).toBe("名称不能为空");
    expect(validateEntryName("  ")).toBe("名称不能为空");
    expect(validateEntryName("a/b")).toContain("不能包含");
    expect(validateEntryName("a:b")).toContain("不能包含");
    expect(validateEntryName(".hidden")).toBe("名称不能以点开头");
    expect(validateEntryName("name.")).toBe("名称不能以空格或点结尾");
    expect(validateEntryName("con")).toBe("该名称是系统保留名");
    expect(validateEntryName("x".repeat(61))).toContain("60");
  });
});

describe("buildLibraryTree", () => {
  const keys = [
    "notes/工作/.group",
    "notes/工作/周报.md",
    "notes/工作/2026/计划.md",
    "notes/读书笔记.md",
    "notes/空分组/.group",
    "notes/封面.png",
  ];

  it("由文件键还原分组与笔记，忽略非 Markdown 文件", () => {
    const tree = buildLibraryTree(keys);
    expect(tree.map((node) => [node.kind, node.name])).toEqual([
      ["directory", "工作"],
      ["directory", "空分组"],
      ["file", "读书笔记"],
    ]);
    const work = tree[0]!;
    expect(work.kind).toBe("directory");
    if (work.kind !== "directory") return;
    expect(work.children?.map((node) => node.name)).toEqual(["2026", "周报"]);
    // 顶层分组默认展开
    expect(work.expanded).toBe(true);
  });

  it("用标记文件保留空分组，并按给定展开集合恢复状态", () => {
    const tree = buildLibraryTree(keys, new Set(["空分组"]));
    const empty = findNode(tree, "空分组");
    expect(empty?.kind).toBe("directory");
    if (empty?.kind === "directory") expect(empty.children).toEqual([]);
    expect(expandedGroups(tree)).toEqual(new Set(["空分组"]));
  });

  it("统计分组下的笔记数量", () => {
    const tree = buildLibraryTree(keys);
    expect(countNotes(tree, "工作")).toBe(2);
    expect(countNotes(tree, "空分组")).toBe(0);
  });
});

describe("路径与展示", () => {
  it("去掉扩展名作为标题", () => {
    expect(noteTitle("周报.md")).toBe("周报");
    expect(noteTitle("report.MD")).toBe("report");
    expect(normalizeNoteName(" 周报.md ")).toBe("周报");
  });

  it("判断分组归属并替换前缀", () => {
    expect(isUnderGroup("notes/工作/a.md", "工作")).toBe(true);
    expect(isUnderGroup("notes/工作台/a.md", "工作")).toBe(false);
    expect(replaceGroupPrefix("工作/2026/计划.md", "工作", "项目")).toBe("项目/2026/计划.md");
    expect(replaceGroupPrefix("读书/a.md", "工作", "项目")).toBe("读书/a.md");
  });
});

describe("reparentPath / isWithin / nextAvailableName", () => {
  it("移动时保留文件名并支持根目录", () => {
    expect(reparentPath("工作/周报.md", "归档")).toBe("归档/周报.md");
    expect(reparentPath("工作/2026/计划.md", "")).toBe("计划.md");
    expect(reparentPath("工作", "归档/2026")).toBe("归档/2026/工作");
  });

  it("判断路径是否在分组内，避免把分组拖进自身", () => {
    expect(isWithin("工作", "工作")).toBe(true);
    expect(isWithin("工作/2026", "工作")).toBe(true);
    expect(isWithin("工作台", "工作")).toBe(false);
    expect(isWithin("anything", "")).toBe(true);
  });

  it("默认名称冲突时追加序号", () => {
    const taken = new Set(["新笔记", "新笔记 2"]);
    expect(nextAvailableName("新笔记", (name) => taken.has(name))).toBe("新笔记 3");
    expect(nextAvailableName("新分组", (name) => taken.has(name))).toBe("新分组");
  });
});
