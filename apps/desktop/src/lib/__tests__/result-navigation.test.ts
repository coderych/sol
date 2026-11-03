import { describe, expect, it } from "vite-plus/test";
import {
  aggregateRows,
  groupSequence,
  resultIndex,
  moveInRows,
  moveLinear,
  selectionVisible,
} from "../result-navigation.js";

const groups = [
  { id: "recent", results: [{ id: "a" }, { id: "b" }, { id: "c" }] },
  { id: "apps", results: [{ id: "d" }, { id: "e" }] },
];
const indexOf = (id: string) => ["a", "b", "c", "d", "e"].indexOf(id);

describe("aggregate result rows", () => {
  it("keeps one full row per collapsed group and wraps expanded groups", () => {
    expect(aggregateRows(groups, [], 2, indexOf)).toEqual([
      [0, 1],
      [3, 4],
    ]);
    expect(aggregateRows(groups, ["recent", "apps"], 2, indexOf)).toEqual([[0, 1], [2], [3, 4]]);
  });

  it("ignores results that are not in the flat result list", () => {
    expect(
      aggregateRows([{ id: "recent", results: [{ id: "missing" }, { id: "a" }] }], [], 2, indexOf),
    ).toEqual([[0]]);
  });
});

describe("uTools-style navigation", () => {
  const rows = [[0, 1, 2], [3, 4], [5]];

  it("moves vertically by column, clamps on shorter rows and wraps", () => {
    expect(moveInRows(rows, 1, "down")).toBe(4);
    expect(moveInRows(rows, 2, "down")).toBe(4);
    expect(moveInRows(rows, 4, "down")).toBe(5);
    expect(moveInRows(rows, 5, "down")).toBe(0);
    expect(moveInRows(rows, 0, "up")).toBe(5);
    expect(moveInRows(rows, 3, "up")).toBe(0);
  });

  it("returns the first visible item when the selection is hidden", () => {
    expect(moveInRows(rows, 99, "down")).toBe(0);
    expect(moveInRows([], 3, "up")).toBe(3);
    expect(selectionVisible(rows, 4)).toBe(true);
    expect(selectionVisible(rows, 99)).toBe(false);
  });

  it("wraps around in list mode", () => {
    expect(moveLinear(0, -1, 3)).toBe(2);
    expect(moveLinear(2, 1, 3)).toBe(0);
    expect(moveLinear(-1, 1, 3)).toBe(0);
    expect(moveLinear(-1, -1, 3)).toBe(2);
    expect(moveLinear(0, 1, 0)).toBe(-1);
  });

  it("follows the screenshot path using the actual column after every move", () => {
    const rows = [[0, 1, 2, 3, 4, 5, 6, 7], [8, 9], [10]];
    let selected = 6;
    const path = Array.from({ length: 6 }, () => {
      selected = moveInRows(rows, selected, "down");
      return selected;
    });
    expect(path).toEqual([9, 10, 0, 8, 10, 0]);
    expect(moveInRows(rows, 9, "up")).toBe(1);
  });

  it("moves horizontally within the current group and loops at its boundary", () => {
    const sequence = groupSequence(groups, 1, ["recent"], 2);
    expect(sequence).toEqual([0, 1, 2]);
    expect(sequence[moveLinear(2, 1, sequence.length)]).toBe(0);
    expect(sequence[moveLinear(0, -1, sequence.length)]).toBe(2);
    expect(groupSequence(groups, 3, [], 2)).toEqual([3, 4]);
  });

  it("assigns different positions to the same result in best and source groups", () => {
    const repeated = [
      { id: "best", results: [{ id: "a" }] },
      { id: "apps", results: [{ id: "a" }, { id: "b" }] },
    ];
    const rows = aggregateRows(repeated, [], 2, (id, group) => resultIndex(repeated, group, id));
    expect(rows).toEqual([[0], [1, 2]]);
    expect(moveInRows(rows, 0, "down")).toBe(1);
  });
});
