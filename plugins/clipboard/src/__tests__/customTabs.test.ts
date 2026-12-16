import { describe, expect, it } from "vite-plus/test";
import {
  addItemToCustomTab,
  createCustomTab,
  deleteCustomTab,
  loadCustomTabItems,
  removeItemFromCustomTab,
  renameCustomTab,
  type CustomTab,
} from "../lib/customTabs.js";

describe("custom tabs helpers", () => {
  it("creates, renames, and deletes custom tabs", () => {
    const empty: CustomTab[] = [];
    expect(createCustomTab(empty, "   ").created).toBeNull();

    const first = createCustomTab(empty, "  工作常用  ");
    expect(first.created?.name).toBe("工作常用");
    expect(first.tabs).toHaveLength(1);

    const renamed = renameCustomTab(first.tabs, first.created!.id, "开发片段");
    expect(renamed[0]?.name).toBe("开发片段");

    const unchanged = renameCustomTab(renamed, first.created!.id, "   ");
    expect(unchanged[0]?.name).toBe("开发片段");

    const deleted = deleteCustomTab(renamed, first.created!.id);
    expect(deleted).toHaveLength(0);
  });

  it("adds and removes items without duplicates", () => {
    const { tabs, created } = createCustomTab([], "收藏夹");
    const tabId = created!.id;

    const added1 = addItemToCustomTab(tabs, tabId, "item-1");
    const added2 = addItemToCustomTab(added1, tabId, "item-2");
    const deduped = addItemToCustomTab(added2, tabId, "item-1");

    expect(deduped[0]?.itemIds).toEqual(["item-2", "item-1"]);

    const removed = removeItemFromCustomTab(deduped, tabId, "item-1");
    expect(removed[0]?.itemIds).toEqual(["item-2"]);
  });

  it("loads all saved records, including those outside the first history page", async () => {
    const tab: CustomTab = { id: "tab", name: "日常", itemIds: ["older", "missing", "newer"] };
    const records = { older: { id: "older", createdAt: 1 }, newer: { id: "newer", createdAt: 2 } };
    const result = await loadCustomTabItems(
      tab,
      async (id) => records[id as keyof typeof records] ?? null,
    );
    expect(result.items.map((record) => record.id)).toEqual(["newer", "older"]);
    expect(result.missingIds).toEqual(["missing"]);
  });
});
