import { describe, expect, it } from "vite-plus/test";
import {
  createRow,
  createSheet,
  formatSheetTimestamp,
  isSheetEmpty,
  normalizeStore,
  sheetDisplayTitle,
  sheetPreview,
} from "../sheets.js";

describe("sheets helpers", () => {
  it("格式化右侧历史列表时间戳与自定义标题", () => {
    const ts = new Date(2026, 4, 21, 15, 30).getTime();
    expect(formatSheetTimestamp(ts)).toBe("2026/05/21 15:30");
    expect(sheetDisplayTitle({ title: "", updatedAt: ts })).toBe("2026/05/21 15:30");
    expect(sheetDisplayTitle({ title: "五月预算", updatedAt: ts })).toBe("五月预算");
    expect(isSheetEmpty(createSheet())).toBe(true);
    expect(isSheetEmpty(createSheet([createRow("1+2")]))).toBe(false);
  });

  it("忽略缺少块式行的旧稿纸", () => {
    expect(normalizeStore({ sheets: [{ id: "s1", content: "1+2" }] })).toBeNull();
    expect(normalizeStore({ sheets: [{ id: "s1", rows: ["1+2"] }] })).toBeNull();
  });

  it("规范化存储并在 activeId 失效时回退到第一项", () => {
    const first = createSheet([createRow("1+1", "备注")]);
    const store = normalizeStore({ activeId: "missing", sheets: [first] });
    expect(store?.activeId).toBe(first.id);
    expect(sheetPreview(first)).toBe("1+1（备注）");
  });
});
