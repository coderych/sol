import { describe, expect, it } from "vite-plus/test";
import {
  createRow,
  createSheet,
  formatSheetTimestamp,
  isSheetEmpty,
  migrateLegacyPad,
  normalizeStore,
  rowsFromContent,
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

  it("从自由文本拆分块式行并保留备注", () => {
    const rows = rowsFromContent("100 + 200 # 房租\n300 * 2\n# 仅备注");
    expect(rows.map((r) => ({ text: r.text, note: r.note }))).toEqual([
      { text: "100 + 200", note: "房租" },
      { text: "300 * 2", note: "" },
      { text: "", note: "仅备注" },
    ]);
  });

  it("迁移旧版 rows 与上一版 content 结构", () => {
    const legacy = migrateLegacyPad({
      rows: [
        { text: "55+88+7689*543", note: "" },
        { text: "2^5+888+99x878.467", note: "备注说明 ABC" },
      ],
    });
    expect(legacy?.sheets[0]?.rows).toHaveLength(2);
    expect(legacy?.sheets[0]?.rows[1]?.note).toBe("备注说明 ABC");

    const fromContent = normalizeStore({
      activeId: "s1",
      sheets: [{ id: "s1", content: "1+2 # 测试", updatedAt: 1000 }],
    });
    expect(fromContent?.sheets[0]?.rows[0]).toMatchObject({ text: "1+2", note: "测试" });
  });

  it("规范化存储并在 activeId 失效时回退到第一项", () => {
    const first = createSheet([createRow("1+1", "备注")]);
    const store = normalizeStore({ activeId: "missing", sheets: [first] });
    expect(store?.activeId).toBe(first.id);
    expect(sheetPreview(first)).toBe("1+1（备注）");
  });
});
