import { describe, expect, it } from "vite-plus/test";
import {
  AGGREGATE_GAP,
  aggregateCardSize,
  aggregateColumns,
  aggregateHeight,
} from "../aggregate-layout.js";

describe("aggregate layout", () => {
  it("fits full cards into the panel width", () => {
    const columns = aggregateColumns(720);
    expect(columns).toBe(8);
    const card = aggregateCardSize(720, columns);
    expect(columns * card + (columns - 1) * AGGREGATE_GAP).toBeCloseTo(704, 4);
  });

  it("grows with wrapped rows but stops at the scroll budget", () => {
    const collapsed = aggregateHeight([{ id: "apps", count: 20 }], [], 8, 720);
    const expanded = aggregateHeight([{ id: "apps", count: 20 }], ["apps"], 8, 720);
    expect(expanded).toBeGreaterThan(collapsed);
    const huge = aggregateHeight([{ id: "apps", count: 200 }], ["apps"], 8, 720);
    expect(huge).toBeGreaterThan(420);
    expect(aggregateHeight([{ id: "apps", count: 200 }], ["apps"], 8, 720, 300)).toBe(300);
  });

  it("uses at least one column for narrow panels", () => {
    expect(aggregateColumns(0)).toBe(1);
    expect(aggregateCardSize(0, 1)).toBe(1);
  });
});
