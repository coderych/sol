export type NavigationDirection = "up" | "down";

/** 聚合模式的一行；值为结果在全局结果数组中的下标。 */
export type ResultRow = number[];

type ResultGroup = { id: string; results: ReadonlyArray<{ id: string }> };

/** 同一结果可以出现在多个分组；选中位置按分组内的展示实例计算。 */
export function resultIndex(
  groups: readonly ResultGroup[],
  groupId: string,
  resultId: string,
): number {
  let offset = 0;
  for (const group of groups) {
    if (group.id === groupId) {
      const position = group.results.findIndex((result) => result.id === resultId);
      return position < 0 ? -1 : offset + position;
    }
    offset += group.results.length;
  }
  return -1;
}

/** 左右键仅在当前分组内循环。 */
export function groupSequence(
  groups: readonly ResultGroup[],
  current: number,
  expanded: readonly string[],
  columns: number,
): number[] {
  let offset = 0;
  for (const group of groups) {
    const count = group.results.length;
    if (current >= offset && current < offset + count) {
      const visible = expanded.includes(group.id) ? count : Math.min(count, Math.max(1, columns));
      return Array.from({ length: visible }, (_, index) => offset + index);
    }
    offset += count;
  }
  return [];
}

/** 折叠时每组显示一整行，展开后按列换行；返回可见的二维行。 */
export function aggregateRows(
  groups: ReadonlyArray<{ id: string; results: ReadonlyArray<{ id: string }> }>,
  expanded: readonly string[],
  columns: number,
  indexOf: (resultId: string, groupId: string) => number,
): ResultRow[] {
  const width = Math.max(1, columns);
  const rows: ResultRow[] = [];
  for (const group of groups) {
    const visible = expanded.includes(group.id) ? group.results : group.results.slice(0, width);
    for (let start = 0; start < visible.length; start += width) {
      const row = visible
        .slice(start, start + width)
        .map((result) => indexOf(result.id, group.id))
        .filter((index) => index >= 0);
      if (row.length > 0) {
        rows.push(row);
      }
    }
  }
  return rows;
}

/** 列表模式上下移动；到边界后循环。 */
export function moveLinear(current: number, delta: 1 | -1, count: number): number {
  if (count <= 0) {
    return -1;
  }
  if (current < 0) {
    return delta > 0 ? 0 : count - 1;
  }
  return (current + delta + count) % count;
}

/**
 * 上下从当前卡片的实际列跨行/跨组；短行落到末项，首尾行循环。
 * 当前项不在可见行中时，回到第一个可见项。
 */
export function moveInRows(
  rows: readonly ResultRow[],
  current: number,
  direction: NavigationDirection,
): number {
  if (rows.length === 0) {
    return current;
  }
  const fallback = rows[0]?.[0] ?? current;
  let rowIndex = -1;
  let column = 0;
  for (let index = 0; index < rows.length; index += 1) {
    const position = rows[index]!.indexOf(current);
    if (position >= 0) {
      rowIndex = index;
      column = position;
      break;
    }
  }
  if (rowIndex < 0) {
    return fallback;
  }
  const targetRow = rows[(rowIndex + (direction === "down" ? 1 : -1) + rows.length) % rows.length]!;
  return targetRow[Math.min(column, targetRow.length - 1)]!;
}

export function selectionVisible(rows: readonly ResultRow[], current: number): boolean {
  return rows.some((row) => row.includes(current));
}
