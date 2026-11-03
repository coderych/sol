export const AGGREGATE_GAP = 8;
export const AGGREGATE_MIN_CARD = 80;
const AGGREGATE_COLUMN_PADDING = 16;
const AGGREGATE_CARD_PADDING = 32;
const AGGREGATE_VERTICAL_PADDING = 16;
const AGGREGATE_GROUP_HEADER = 28;
const AGGREGATE_MAX_HEIGHT = 420;

/** 面板宽度扣除结果区左右内边距后可容纳的整列数。 */
export function aggregateColumns(panelWidth: number): number {
  const content = Math.max(0, panelWidth - AGGREGATE_COLUMN_PADDING);
  return Math.max(1, Math.floor((content + AGGREGATE_GAP) / (AGGREGATE_MIN_CARD + AGGREGATE_GAP)));
}

/** 卡片宽度由列数均分；再扣除结果区与网格自身的左右 padding。 */
export function aggregateCardSize(panelWidth: number, columns: number): number {
  const width = Math.max(1, columns);
  const content = Math.max(0, panelWidth - AGGREGATE_CARD_PADDING);
  return Math.max(1, (content - (width - 1) * AGGREGATE_GAP) / width);
}

export interface AggregateGroupShape {
  id: string;
  count: number;
}

export function aggregateHeight(
  groups: readonly AggregateGroupShape[],
  expanded: readonly string[],
  columns: number,
  panelWidth: number,
  maxHeight = AGGREGATE_MAX_HEIGHT,
): number {
  const width = Math.max(1, columns);
  const card = aggregateCardSize(panelWidth, columns);
  let height = AGGREGATE_VERTICAL_PADDING;
  groups.forEach((group, index) => {
    const visible = expanded.includes(group.id) ? group.count : Math.min(group.count, width);
    const rows = Math.max(1, Math.ceil(visible / width));
    height += AGGREGATE_GROUP_HEADER + rows * card + (rows - 1) * AGGREGATE_GAP;
    if (index < groups.length - 1) {
      height += AGGREGATE_GAP;
    }
  });
  return Math.min(maxHeight, Math.ceil(height));
}
