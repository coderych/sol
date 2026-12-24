import { describe, expect, it } from "vite-plus/test";
import {
  buildScratchTree,
  collectDescendantGroupIds,
  countGroupContents,
  formatScratchPathLabel,
  isGroupDescendant,
  sanitizeGroupName,
  validateGroupName,
  type ScratchGroupRecord,
  type ScratchpadRecord,
} from "../scratch.js";

const groups: ScratchGroupRecord[] = [
  { id: "g1", name: "后端", parentId: null, updatedAt: 1 },
  { id: "g2", name: "SQL", parentId: "g1", updatedAt: 2 },
  { id: "g3", name: "前端", parentId: null, updatedAt: 3 },
];

const drafts: ScratchpadRecord[] = [
  { id: "s1", title: "接口 JSON", languageId: "auto", groupId: "g1", updatedAt: 10 },
  { id: "s2", title: "查询语句", languageId: "sql", groupId: "g2", updatedAt: 11 },
  { id: "s3", title: "临时备忘", languageId: "auto", groupId: null, updatedAt: 12 },
  { id: "s4", title: "孤儿草稿", languageId: "auto", groupId: "missing", updatedAt: 13 },
];

describe("scratch grouping model", () => {
  it("builds nested tree with groups before drafts and lifts orphan drafts to root", () => {
    const tree = buildScratchTree(groups, drafts, new Set(["g1"]));
    expect(tree.map((n) => (n.kind === "group" ? `G:${n.name}` : `D:${n.title}`))).toEqual([
      "G:前端",
      "G:后端",
      "D:临时备忘",
      "D:孤儿草稿",
    ]);
    const backend = tree.find((n) => n.kind === "group" && n.id === "g1")!;
    expect(backend.kind).toBe("group");
    if (backend.kind === "group") {
      expect(backend.expanded).toBe(true);
      expect(backend.children.map((n) => (n.kind === "group" ? n.name : n.title))).toEqual([
        "SQL",
        "接口 JSON",
      ]);
    }
  });

  it("detects ancestor/descendant cycles when moving groups", () => {
    expect(isGroupDescendant(groups, "g1", "g1")).toBe(true);
    expect(isGroupDescendant(groups, "g2", "g1")).toBe(true);
    expect(isGroupDescendant(groups, "g3", "g1")).toBe(false);
    expect(isGroupDescendant(groups, null, "g1")).toBe(false);
  });

  it("collects descendant groups and counts nested drafts accurately", () => {
    expect([...collectDescendantGroupIds(groups, "g1")].sort()).toEqual(["g1", "g2"]);
    expect(countGroupContents(groups, drafts, "g1")).toEqual({ subgroupCount: 1, draftCount: 2 });
    expect(countGroupContents(groups, drafts, "g3")).toEqual({ subgroupCount: 0, draftCount: 0 });
  });

  it("formats breadcrumb path labels and validates group names", () => {
    expect(formatScratchPathLabel(groups, drafts[1]!)).toBe("速记草稿 / 后端 / SQL / 查询语句");
    expect(formatScratchPathLabel(groups, drafts[2]!)).toBe("速记草稿 / 临时备忘");
    expect(sanitizeGroupName("  API / 调试  ")).toBe("API   调试");
    expect(validateGroupName("  ", ["后端"])).toBe("分组名称不能为空");
    expect(validateGroupName("后端", ["后端", "前端"])).toBe("同级下已存在同名分组");
    expect(validateGroupName("后端", ["后端", "前端"], "后端")).toBeNull();
  });
});
