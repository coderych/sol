import { lift, setBlockType, toggleMark, wrapIn } from "@milkdown/kit/prose/commands";
import { InputRule, inputRules } from "@milkdown/kit/prose/inputrules";
import { keymap } from "@milkdown/kit/prose/keymap";
import type { Node as ProseNode, Schema } from "@milkdown/kit/prose/model";
import { liftListItem, sinkListItem } from "@milkdown/kit/prose/schema-list";
import {
  type Command,
  type EditorState,
  Plugin,
  PluginKey,
  TextSelection,
  type Transaction,
} from "@milkdown/kit/prose/state";
import {
  TableMap,
  addColumnAfter,
  addColumnBefore,
  deleteColumn,
  deleteTable,
  findTable,
  goToNextCell,
  isInTable,
} from "@milkdown/kit/prose/tables";
import type { EditorView } from "@milkdown/kit/prose/view";
import {
  CODE_AUTO_PAIRS,
  computeAutoIndent,
  hasDoubleTrailingBlankLines,
  indentCodeSelection,
} from "./code-folding.js";
import {
  findActiveMarkContext,
  isHorizontalRuleLine,
  parseCodeFenceLine,
  parseQuickTableHeader,
} from "./typora.js";

export type BlockKindTarget =
  | "paragraph"
  | "h1"
  | "h2"
  | "h3"
  | "h4"
  | "h5"
  | "h6"
  | "quote"
  | "ul"
  | "ol"
  | "task"
  | "code"
  | "table"
  | "hr";

export interface MarkTextInteractionCallbacks {
  onRequestLinkEdit?: (view: EditorView, from: number, to: number) => void;
  onBlockChanged?: () => void;
}

/* ---------- 顶层块定位与操作 ---------- */

export interface TopLevelBlockInfo {
  node: ProseNode;
  pos: number;
  index: number;
}

export function findTopLevelBlockAt(doc: ProseNode, pos: number): TopLevelBlockInfo | null {
  if (doc.childCount === 0) return null;
  const clamped = Math.max(0, Math.min(pos, doc.content.size));
  const resolved = doc.resolve(clamped);
  if (resolved.depth === 0) {
    let offset = 0;
    for (let i = 0; i < doc.childCount; i += 1) {
      const child = doc.child(i);
      if (clamped <= offset + child.nodeSize) {
        return { node: child, pos: offset, index: i };
      }
      offset += child.nodeSize;
    }
    const last = doc.lastChild;
    return last
      ? { node: last, pos: doc.content.size - last.nodeSize, index: doc.childCount - 1 }
      : null;
  }
  const index = resolved.index(0);
  const blockPos = resolved.before(1);
  const node = doc.child(index);
  return { node, pos: blockPos, index };
}

/** 构造 GFM 表格节点（带表头与内容行）。 */
export function buildTableNode(schema: Schema, headers: string[], bodyRows = 1): ProseNode | null {
  const tableType = schema.nodes.table;
  const headerRowType = schema.nodes.table_header_row ?? schema.nodes.table_row;
  const rowType = schema.nodes.table_row;
  const headerCellType = schema.nodes.table_header;
  const cellType = schema.nodes.table_cell;
  const paragraphType = schema.nodes.paragraph;
  if (!tableType || !headerRowType || !rowType || !headerCellType || !cellType || !paragraphType) {
    return null;
  }

  const headerCells = headers.map((label) =>
    headerCellType.create(null, paragraphType.create(null, label ? schema.text(label) : undefined)),
  );
  const rows: ProseNode[] = [headerRowType.create(null, headerCells)];
  for (let r = 0; r < bodyRows; r += 1) {
    const cells = headers.map(() => cellType.createAndFill()!);
    rows.push(rowType.create(null, cells));
  }
  return tableType.create(null, rows);
}

/** 上移/下移当前顶层块（Alt+Up / Alt+Down）。 */
export function moveTopLevelBlock(direction: -1 | 1): Command {
  return (state, dispatch) => {
    const info = findTopLevelBlockAt(state.doc, state.selection.from);
    if (!info) return false;
    const targetIndex = info.index + direction;
    if (targetIndex < 0 || targetIndex >= state.doc.childCount) return false;

    const neighbor = state.doc.child(targetIndex);
    const relativeCursor = state.selection.from - info.pos;

    if (!dispatch) return true;

    const tr = state.tr;
    if (direction === -1) {
      const neighborPos = info.pos - neighbor.nodeSize;
      tr.delete(info.pos, info.pos + info.node.nodeSize);
      tr.insert(neighborPos, info.node);
      const nextPos = Math.min(neighborPos + relativeCursor, tr.doc.content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(nextPos)));
    } else {
      const afterNeighbor = info.pos + info.node.nodeSize + neighbor.nodeSize;
      tr.insert(afterNeighbor, info.node);
      tr.delete(info.pos, info.pos + info.node.nodeSize);
      const newBlockPos = info.pos + neighbor.nodeSize;
      const nextPos = Math.min(newBlockPos + relativeCursor, tr.doc.content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(nextPos)));
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** 拖拽重排顶层块到指定索引位置（targetIndex 为移除前的目标插槽 0..childCount）。 */
export function reorderTopLevelBlock(
  view: EditorView,
  fromIndex: number,
  targetIndex: number,
): boolean {
  const { doc } = view.state;
  if (fromIndex < 0 || fromIndex >= doc.childCount) return false;
  if (targetIndex < 0 || targetIndex > doc.childCount) return false;
  if (targetIndex === fromIndex || targetIndex === fromIndex + 1) return false;

  let fromPos = 0;
  for (let i = 0; i < fromIndex; i += 1) fromPos += doc.child(i).nodeSize;
  const movingNode = doc.child(fromIndex);

  let insertPos = 0;
  for (let i = 0; i < targetIndex; i += 1) insertPos += doc.child(i).nodeSize;

  const tr = view.state.tr;
  if (insertPos > fromPos) {
    tr.insert(insertPos, movingNode);
    tr.delete(fromPos, fromPos + movingNode.nodeSize);
    const landing = insertPos - movingNode.nodeSize;
    tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(landing + 1, tr.doc.content.size))));
  } else {
    tr.delete(fromPos, fromPos + movingNode.nodeSize);
    tr.insert(insertPos, movingNode);
    tr.setSelection(
      TextSelection.near(tr.doc.resolve(Math.min(insertPos + 1, tr.doc.content.size))),
    );
  }
  view.dispatch(tr.scrollIntoView());
  view.focus();
  return true;
}

/** 复制指定或当前顶层块到正下方（Mod+Shift+D）。 */
export function duplicateBlockAt(blockPos?: number): Command {
  return (state, dispatch) => {
    const info = findTopLevelBlockAt(state.doc, blockPos ?? state.selection.from);
    if (!info) return false;
    if (!dispatch) return true;
    const insertAt = info.pos + info.node.nodeSize;
    const tr = state.tr.insert(insertAt, info.node.copy(info.node.content));
    tr.setSelection(
      TextSelection.near(tr.doc.resolve(Math.min(insertAt + 1, tr.doc.content.size))),
    );
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** 删除指定或当前顶层块；若文档仅剩该块则替换为空段落。 */
export function deleteBlockAt(blockPos?: number): Command {
  return (state, dispatch) => {
    const info = findTopLevelBlockAt(state.doc, blockPos ?? state.selection.from);
    if (!info) return false;
    if (!dispatch) return true;
    const tr = state.tr;
    if (state.doc.childCount <= 1) {
      const paragraph = state.schema.nodes.paragraph?.create();
      if (!paragraph) return false;
      tr.replaceWith(0, state.doc.content.size, paragraph);
      tr.setSelection(TextSelection.near(tr.doc.resolve(1)));
    } else {
      tr.delete(info.pos, info.pos + info.node.nodeSize);
      const nextPos = Math.min(info.pos, tr.doc.content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(Math.max(0, nextPos))));
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** 在指定顶层块的上方或下方插入空段落并聚焦。 */
export function insertParagraphAround(blockPos: number, side: "before" | "after"): Command {
  return (state, dispatch) => {
    const info = findTopLevelBlockAt(state.doc, blockPos);
    const paragraph = state.schema.nodes.paragraph?.create();
    if (!info || !paragraph) return false;
    if (!dispatch) return true;
    const insertAt = side === "before" ? info.pos : info.pos + info.node.nodeSize;
    const tr = state.tr.insert(insertAt, paragraph);
    tr.setSelection(TextSelection.near(tr.doc.resolve(insertAt + 1)));
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** 切换标题层级；若当前已是同一层级，则退回正文段落（MarkText 行为）。 */
export function toggleHeadingLevel(level: number): Command {
  return (state, dispatch) => {
    const { heading, paragraph } = state.schema.nodes;
    if (!heading || !paragraph) return false;
    const $from = state.selection.$from;
    if ($from.parent.type === heading && Number($from.parent.attrs.level) === level) {
      return setBlockType(paragraph)(state, dispatch);
    }
    return setBlockType(heading, { level })(state, dispatch);
  };
}

/** 调整标题层级（delta = +1 升级标题 / 段落→H1；delta = -1 降级标题 / H1→段落）。 */
export function adjustHeadingLevel(delta: 1 | -1): Command {
  return (state, dispatch) => {
    const { heading, paragraph } = state.schema.nodes;
    if (!heading || !paragraph) return false;
    const parent = state.selection.$from.parent;
    if (parent.type === heading) {
      const current = Number(parent.attrs.level ?? 1);
      const next = current + delta;
      if (next < 1) return setBlockType(paragraph)(state, dispatch);
      if (next > 6) return false;
      return setBlockType(heading, { level: next })(state, dispatch);
    }
    if (parent.type === paragraph && delta === 1) {
      return setBlockType(heading, { level: 1 })(state, dispatch);
    }
    return false;
  };
}

/** 清除选区或当前光标所在行内格式（Mod+\）。 */
export function clearInlineFormatting(): Command {
  return (state, dispatch) => {
    const { selection } = state;
    const { doc } = state;
    if (!selection.empty) {
      if (!dispatch) return true;
      let tr = state.tr;
      for (const markName of ["strong", "emphasis", "strike_through", "inlineCode", "link"]) {
        const markType = state.schema.marks[markName];
        if (markType) tr = tr.removeMark(selection.from, selection.to, markType);
      }
      tr = tr.setStoredMarks([]);
      dispatch(tr);
      return true;
    }
    if (selection instanceof TextSelection && selection.$cursor) {
      const caret = selection.$cursor;
      const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
      if (!active) {
        if (state.storedMarks?.length) {
          if (dispatch) dispatch(state.tr.setStoredMarks([]));
          return true;
        }
        return false;
      }
      if (!dispatch) return true;
      let tr = state.tr;
      for (const span of active.spans) {
        tr = tr.removeMark(span.from, span.to, span.mark.type);
      }
      tr = tr.setStoredMarks([]);
      dispatch(tr);
      return true;
    }
    void doc;
    return false;
  };
}

/** 退出当前块容器（代码块 / 表格）并在其后插入或聚焦新段落。 */
function exitBlockBelow(
  state: EditorState,
  dispatch: ((tr: Transaction) => void) | undefined,
  depth: number,
): boolean {
  const paragraph = state.schema.nodes.paragraph?.create();
  if (!paragraph) return false;
  const $from = state.selection.$from;
  const afterPos = $from.after(depth);
  if (!dispatch) return true;
  const tr = state.tr;
  const nextNode = afterPos < state.doc.content.size ? state.doc.nodeAt(afterPos) : null;
  if (nextNode && nextNode.type.name === "paragraph" && nextNode.content.size === 0) {
    tr.setSelection(TextSelection.near(tr.doc.resolve(afterPos + 1)));
  } else {
    tr.insert(afterPos, paragraph);
    tr.setSelection(TextSelection.near(tr.doc.resolve(afterPos + 1)));
  }
  dispatch(tr.scrollIntoView());
  return true;
}

/* ---------- GFM 表格结构与列对齐操作（完整兼容 table_header_row schema，单步可撤回） ---------- */

interface ActiveTableCellContext {
  table: ProseNode;
  tablePos: number;
  tableStart: number;
  map: TableMap;
  row: number;
  col: number;
}

function findActiveTableCell(state: EditorState): ActiveTableCellContext | null {
  const found = findTable(state.selection.$from);
  if (!found) return null;
  const $from = state.selection.$from;
  let cellDepth = $from.depth;
  while (
    cellDepth > 0 &&
    $from.node(cellDepth).type.name !== "table_cell" &&
    $from.node(cellDepth).type.name !== "table_header"
  ) {
    cellDepth -= 1;
  }
  if (cellDepth <= 0) return null;
  const map = TableMap.get(found.node);
  const relCellPos = $from.before(cellDepth) - found.start;
  const rect = map.findCell(relCellPos);
  return {
    table: found.node,
    tablePos: found.pos,
    tableStart: found.start,
    map,
    row: rect.top,
    col: rect.left,
  };
}

function rowOffsetInTable(table: ProseNode, rowIndex: number): number {
  let offset = 0;
  for (let i = 0; i < rowIndex && i < table.childCount; i += 1) {
    offset += table.child(i).nodeSize;
  }
  return offset;
}

function columnDefaultAttrs(table: ProseNode, map: TableMap, col: number): Record<string, unknown> {
  const headerRel = map.map[col];
  const headerCell = headerRel != null ? table.nodeAt(headerRel) : null;
  const attrs: Record<string, unknown> = {};
  if (headerCell) {
    if ("alignment" in headerCell.attrs) attrs.alignment = headerCell.attrs.alignment;
    if ("colwidth" in headerCell.attrs && headerCell.attrs.colwidth != null) {
      attrs.colwidth = headerCell.attrs.colwidth;
    }
  }
  return attrs;
}

export function addTableRow(side: "before" | "after", focusCol?: number): Command {
  return (state, dispatch) => {
    const ctx = findActiveTableCell(state);
    if (!ctx) return false;
    const { table, tablePos, tableStart, map, row, col } = ctx;
    const { schema } = state;
    const headerRowType = schema.nodes.table_header_row;
    const rowType = schema.nodes.table_row;
    const headerCellType = schema.nodes.table_header;
    const cellType = schema.nodes.table_cell;
    if (!rowType || !cellType) return false;

    const targetCol = Math.min(focusCol ?? col, map.width - 1);
    const hasDistinctHeaderRow = Boolean(
      headerRowType && headerRowType !== rowType && headerCellType,
    );

    if (!dispatch) return true;

    const tr = state.tr;
    if (side === "before" && row === 0 && hasDistinctHeaderRow && headerRowType && headerCellType) {
      // Milkdown GFM 约束 table_header_row 必须位于首行：在表头上方插行时新建空表头并将原表头降级为首条数据行
      const oldHeaderRow = table.child(0);
      const newHeaderCells: ProseNode[] = [];
      const demotedBodyCells: ProseNode[] = [];
      for (let c = 0; c < map.width; c += 1) {
        const defaults = columnDefaultAttrs(table, map, c);
        const emptyHeader = headerCellType.createAndFill(defaults);
        if (emptyHeader) newHeaderCells.push(emptyHeader);
        const oldCell = oldHeaderRow.maybeChild(c);
        const demoted = oldCell
          ? cellType.create(oldCell.attrs, oldCell.content, oldCell.marks)
          : cellType.createAndFill(defaults);
        if (demoted) demotedBodyCells.push(demoted);
      }
      const newHeaderRow = headerRowType.create(oldHeaderRow.attrs, newHeaderCells);
      const demotedRow = rowType.create(null, demotedBodyCells);
      tr.replaceWith(tableStart, tableStart + oldHeaderRow.nodeSize, [newHeaderRow, demotedRow]);
      const updatedTable = tr.doc.nodeAt(tablePos);
      if (updatedTable) {
        const nextMap = TableMap.get(updatedTable);
        const focusRel = nextMap.map[targetCol] ?? nextMap.map[0] ?? 0;
        const focusPos = Math.min(tableStart + focusRel + 1, tr.doc.content.size);
        tr.setSelection(TextSelection.near(tr.doc.resolve(focusPos)));
      }
      dispatch(tr.scrollIntoView());
      return true;
    }

    const insertRowIndex = side === "before" ? row : row + 1;
    const insertPos = tableStart + rowOffsetInTable(table, insertRowIndex);
    const newCells: ProseNode[] = [];
    for (let c = 0; c < map.width; c += 1) {
      const cell = cellType.createAndFill(columnDefaultAttrs(table, map, c));
      if (cell) newCells.push(cell);
    }
    const newRow = rowType.create(null, newCells);
    tr.insert(insertPos, newRow);
    const updatedTable = tr.doc.nodeAt(tablePos);
    if (updatedTable) {
      const nextMap = TableMap.get(updatedTable);
      const safeRow = Math.min(insertRowIndex, nextMap.height - 1);
      const focusRel = nextMap.map[safeRow * nextMap.width + targetCol] ?? nextMap.map[0] ?? 0;
      const focusPos = Math.min(tableStart + focusRel + 1, tr.doc.content.size);
      tr.setSelection(TextSelection.near(tr.doc.resolve(focusPos)));
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

export function deleteTableRow(): Command {
  return (state, dispatch) => {
    const ctx = findActiveTableCell(state);
    if (!ctx) return false;
    const { table, tablePos, tableStart, map, row, col } = ctx;
    const { schema } = state;
    const headerRowType = schema.nodes.table_header_row;
    const rowType = schema.nodes.table_row;
    const headerCellType = schema.nodes.table_header;
    const hasDistinctHeaderRow = Boolean(
      headerRowType && headerRowType !== rowType && headerCellType,
    );

    // GFM 表格要求至少保留表头行 + 1 条数据行；若再删行将破坏结构则整表删除（支持一步撤回）
    const minRows = hasDistinctHeaderRow ? 2 : 1;
    if (map.height <= minRows) {
      return deleteTable(state, dispatch);
    }

    if (!dispatch) return true;
    const tr = state.tr;

    if (row === 0 && hasDistinctHeaderRow && headerRowType && headerCellType) {
      // 删除表头行时，将原第一条数据行平滑提升为新表头行
      const oldHeader = table.child(0);
      const firstBody = table.child(1);
      const promotedCells: ProseNode[] = [];
      firstBody.forEach((cell) => {
        promotedCells.push(headerCellType.create(cell.attrs, cell.content, cell.marks));
      });
      const promotedHeader = headerRowType.create(oldHeader.attrs, promotedCells);
      tr.replaceWith(tableStart, tableStart + oldHeader.nodeSize + firstBody.nodeSize, [
        promotedHeader,
      ]);
      const updatedTable = tr.doc.nodeAt(tablePos);
      if (updatedTable) {
        const nextMap = TableMap.get(updatedTable);
        const focusRel = nextMap.map[Math.min(col, nextMap.width - 1)] ?? 0;
        tr.setSelection(
          TextSelection.near(
            tr.doc.resolve(Math.min(tableStart + focusRel + 1, tr.doc.content.size)),
          ),
        );
      }
      dispatch(tr.scrollIntoView());
      return true;
    }

    const rowStart = tableStart + rowOffsetInTable(table, row);
    const rowEnd = rowStart + table.child(row).nodeSize;
    tr.delete(rowStart, rowEnd);
    const updatedTable = tr.doc.nodeAt(tablePos);
    if (updatedTable) {
      const nextMap = TableMap.get(updatedTable);
      const nextRow = Math.min(row, nextMap.height - 1);
      const focusRel = nextMap.map[nextRow * nextMap.width + Math.min(col, nextMap.width - 1)] ?? 0;
      tr.setSelection(
        TextSelection.near(
          tr.doc.resolve(Math.min(tableStart + focusRel + 1, tr.doc.content.size)),
        ),
      );
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/**
 * 同步设置当前列的对齐方式（同时更新表头与该列全部单元格），
 * 避免 Milkdown keepTableAlignPlugin 静默回滚表体单元格修改并产生幽灵撤回步。
 */
export function setTableColumnAlignment(alignment: "left" | "center" | "right"): Command {
  return (state, dispatch) => {
    const ctx = findActiveTableCell(state);
    if (!ctx) return false;
    const { table, tableStart, map, col } = ctx;
    const visited = new Set<number>();
    const targets: Array<{ pos: number; node: ProseNode }> = [];
    for (let r = 0; r < map.height; r += 1) {
      const rel = map.map[r * map.width + col];
      if (rel == null || visited.has(rel)) continue;
      visited.add(rel);
      const cell = table.nodeAt(rel);
      if (cell && cell.attrs.alignment !== alignment) {
        targets.push({ pos: tableStart + rel, node: cell });
      }
    }
    if (!targets.length) return false;
    if (!dispatch) return true;
    const tr = state.tr;
    for (const target of targets) {
      tr.setNodeMarkup(target.pos, undefined, { ...target.node.attrs, alignment });
    }
    dispatch(tr);
    return true;
  };
}

/* ---------- 表格垂直导航（Enter 移至下一行同列 / 末行自动增行） ---------- */

function moveDownInTable(state: EditorState, dispatch?: (tr: Transaction) => void): boolean {
  const ctx = findActiveTableCell(state);
  if (!ctx) return false;
  const { tableStart, map, row, col } = ctx;
  if (row + 1 < map.height) {
    const nextCellRel = map.map[(row + 1) * map.width + col]!;
    const targetPos = tableStart + nextCellRel + 1;
    if (dispatch) {
      const tr = state.tr.setSelection(TextSelection.near(state.doc.resolve(targetPos)));
      dispatch(tr.scrollIntoView());
    }
    return true;
  }
  // 已在末行：自动在下方新增一行并聚焦同列单元格
  return addTableRow("after", col)(state, dispatch);
}

function isAtLastTableCell(state: EditorState): boolean {
  const found = findTable(state.selection.$from);
  if (!found) return false;
  const map = TableMap.get(found.node);
  const $from = state.selection.$from;
  let cellDepth = $from.depth;
  while (
    cellDepth > 0 &&
    $from.node(cellDepth).type.name !== "table_cell" &&
    $from.node(cellDepth).type.name !== "table_header"
  ) {
    cellDepth -= 1;
  }
  if (cellDepth <= 0) return false;
  const relPos = $from.before(cellDepth) - found.start;
  const lastCellRel = map.map[map.map.length - 1];
  return relPos === lastCellRel;
}

/* ---------- 智能 Enter（MarkText 核心交互） ---------- */

function isImageOnlyParagraph(node: ProseNode | null | undefined): boolean {
  return Boolean(
    node &&
    node.type.name === "paragraph" &&
    node.childCount === 1 &&
    node.firstChild?.type.name === "image",
  );
}

export const handleSmartEnter: Command = (state, dispatch) => {
  const { selection, schema } = state;
  const { $from } = selection;
  const parent = $from.parent;

  // 0. 独占图片段落内回车：在图片上方或下方插入干净空段落，避免把图片拆分出多余空行
  if (selection.empty && isImageOnlyParagraph(parent)) {
    const paragraphType = schema.nodes.paragraph;
    if (!paragraphType) return false;
    if (!dispatch) return true;
    const insertAt = $from.parentOffset === 0 ? $from.before() : $from.after();
    const tr = state.tr.insert(insertAt, paragraphType.create());
    tr.setSelection(TextSelection.near(tr.doc.resolve(insertAt + 1)));
    dispatch(tr.scrollIntoView());
    return true;
  }

  // 1. 代码块内：三次回车退出，否则自动缩进
  if (parent.type.name === "code_block") {
    const code = parent.textContent;
    const cursorOffset = $from.parentOffset;
    if (selection.empty && hasDoubleTrailingBlankLines(code, cursorOffset)) {
      if (!dispatch) return true;
      const blockPos = $from.before();
      const trimFrom = $from.pos - 2;
      const tr = state.tr.delete(trimFrom, $from.pos);
      const mappedAfter = tr.mapping.map(blockPos + parent.nodeSize);
      const paragraph = schema.nodes.paragraph?.create();
      if (paragraph) {
        tr.insert(mappedAfter, paragraph);
        tr.setSelection(TextSelection.near(tr.doc.resolve(mappedAfter + 1)));
      }
      dispatch(tr.scrollIntoView());
      return true;
    }
    if (!dispatch) return true;
    const indent = computeAutoIndent(code.slice(0, cursorOffset));
    dispatch(state.tr.insertText(`\n${indent}`).scrollIntoView());
    return true;
  }

  // 2. 表格内：Enter 跳至下一行同列（末行自动增行），不再粗暴退出表格
  if (isInTable(state)) {
    return moveDownInTable(state, dispatch);
  }

  // 3. 标题内：开头回车上方插空行，末尾回车下方建正文，中间拆分下段转正文
  if (parent.type.name === "heading" && selection.empty) {
    const paragraphType = schema.nodes.paragraph;
    if (!paragraphType) return false;
    if ($from.parentOffset === 0 && parent.content.size > 0) {
      if (!dispatch) return true;
      const before = $from.before();
      const tr = state.tr.insert(before, paragraphType.create());
      // 光标留在原标题行首，直观符合 MarkText / Typora 手感
      const nextHeadingStart = before + 2 + 1;
      tr.setSelection(
        TextSelection.near(tr.doc.resolve(Math.min(nextHeadingStart, tr.doc.content.size))),
      );
      dispatch(tr.scrollIntoView());
      return true;
    }
    if ($from.parentOffset === parent.content.size) {
      if (!dispatch) return true;
      const after = $from.after();
      const tr = state.tr.insert(after, paragraphType.create());
      tr.setSelection(TextSelection.near(tr.doc.resolve(after + 1)));
      dispatch(tr.scrollIntoView());
      return true;
    }
    if (!dispatch) return true;
    const tr = state.tr.split($from.pos, 1, [{ type: paragraphType }]);
    dispatch(tr.scrollIntoView());
    return true;
  }

  // 4. 引用块末空行回车：干净退出引用块
  if (
    parent.type.name === "paragraph" &&
    parent.content.size === 0 &&
    selection.empty &&
    $from.depth >= 2 &&
    $from.node($from.depth - 1).type.name === "blockquote"
  ) {
    const quoteDepth = $from.depth - 1;
    const quoteNode = $from.node(quoteDepth);
    const childIndex = $from.index(quoteDepth);
    if (childIndex === quoteNode.childCount - 1) {
      if (!dispatch) return true;
      const paragraphType = schema.nodes.paragraph!;
      const tr = state.tr;
      if (quoteNode.childCount === 1) {
        tr.replaceWith($from.before(quoteDepth), $from.after(quoteDepth), paragraphType.create());
        tr.setSelection(TextSelection.near(tr.doc.resolve($from.before(quoteDepth) + 1)));
      } else {
        const emptyParaFrom = $from.before();
        const emptyParaTo = $from.after();
        const quoteAfter = $from.after(quoteDepth);
        tr.delete(emptyParaFrom, emptyParaTo);
        const mappedAfter = tr.mapping.map(quoteAfter);
        tr.insert(mappedAfter, paragraphType.create());
        tr.setSelection(TextSelection.near(tr.doc.resolve(mappedAfter + 1)));
      }
      dispatch(tr.scrollIntoView());
      return true;
    }
  }

  // 5. 正文段落回车触发 Markdown 块快捷转换（```lang / --- / | a | b |）
  if (
    parent.type.name === "paragraph" &&
    selection.empty &&
    $from.parentOffset === parent.content.size
  ) {
    const text = parent.textContent;

    const fence = parseCodeFenceLine(text);
    if (fence && schema.nodes.code_block) {
      if (!dispatch) return true;
      const codeNode = schema.nodes.code_block.create({ language: fence.language });
      const tr = state.tr.replaceWith($from.before(), $from.after(), codeNode);
      tr.setSelection(TextSelection.near(tr.doc.resolve($from.before() + 1)));
      dispatch(tr.scrollIntoView());
      return true;
    }

    if (isHorizontalRuleLine(text) && schema.nodes.hr && schema.nodes.paragraph) {
      if (!dispatch) return true;
      const hr = schema.nodes.hr.create();
      const para = schema.nodes.paragraph.create();
      const tr = state.tr.replaceWith($from.before(), $from.after(), [hr, para]);
      const targetPos = $from.before() + hr.nodeSize + 1;
      tr.setSelection(TextSelection.near(tr.doc.resolve(targetPos)));
      dispatch(tr.scrollIntoView());
      return true;
    }

    const tableHeaders = parseQuickTableHeader(text);
    if (tableHeaders) {
      const tableNode = buildTableNode(schema, tableHeaders, 1);
      if (tableNode) {
        if (!dispatch) return true;
        const blockStart = $from.before();
        const tr = state.tr.replaceWith(blockStart, $from.after(), tableNode);
        const map = TableMap.get(tableNode);
        const firstBodyCellRel = map.map[map.width] ?? map.map[0] ?? 0;
        const focusPos = Math.min(blockStart + 1 + firstBodyCellRel + 1, tr.doc.content.size);
        tr.setSelection(TextSelection.near(tr.doc.resolve(focusPos)));
        dispatch(tr.scrollIntoView());
        return true;
      }
    }
  }

  return false;
};

/* ---------- 智能 Backspace（MarkText 核心交互） ---------- */

export const handleSmartBackspace: Command = (state, dispatch) => {
  const { selection, schema } = state;
  if (!selection.empty) return false;
  const { $from } = selection;
  const parent = $from.parent;

  // 0. 空段落紧邻独占图片段落：退格直接删除该空段落，避免卡在图片下方无法删空行
  if (parent.type.name === "paragraph" && parent.content.size === 0 && $from.depth === 1) {
    const blockIndex = $from.index(0);
    if (blockIndex > 0) {
      const prevBlock = state.doc.child(blockIndex - 1);
      if (isImageOnlyParagraph(prevBlock)) {
        if (!dispatch) return true;
        const from = $from.before();
        const to = $from.after();
        const tr = state.tr.delete(from, to);
        const focusPos = Math.max(0, Math.min(from - 1, tr.doc.content.size));
        tr.setSelection(TextSelection.near(tr.doc.resolve(focusPos), -1));
        dispatch(tr.scrollIntoView());
        return true;
      }
    }
  }

  // 0b. 独占图片段落内、光标在图片右侧退格：直接删除图片所在块
  if (
    isImageOnlyParagraph(parent) &&
    $from.parentOffset === parent.content.size &&
    $from.depth === 1
  ) {
    if (!dispatch) return true;
    const tr = state.tr;
    if (state.doc.childCount <= 1) {
      const paragraph = schema.nodes.paragraph?.create();
      if (!paragraph) return false;
      tr.replaceWith(0, state.doc.content.size, paragraph);
      tr.setSelection(TextSelection.near(tr.doc.resolve(1)));
    } else {
      const from = $from.before();
      tr.delete(from, $from.after());
      const nextPos = Math.max(0, Math.min(from, tr.doc.content.size));
      tr.setSelection(TextSelection.near(tr.doc.resolve(nextPos), -1));
    }
    dispatch(tr.scrollIntoView());
    return true;
  }

  // 1. 代码块内：空代码块退格变正文；空括号对退格同时删掉成对符号
  if (parent.type.name === "code_block") {
    if (parent.content.size === 0 && schema.nodes.paragraph) {
      return setBlockType(schema.nodes.paragraph)(state, dispatch);
    }
    const offset = $from.parentOffset;
    const text = parent.textContent;
    if (offset > 0 && offset < text.length) {
      const left = text[offset - 1]!;
      const right = text[offset]!;
      if (CODE_AUTO_PAIRS[left] === right) {
        if (dispatch) dispatch(state.tr.delete($from.pos - 1, $from.pos + 1));
        return true;
      }
    }
    return false;
  }

  // 2. 标题行首退格：H6 → H5 → ... → H1 → 正文（模拟删除一个 #）
  if (parent.type.name === "heading" && $from.parentOffset === 0) {
    const level = Number(parent.attrs.level ?? 1);
    if (level > 1 && schema.nodes.heading) {
      return setBlockType(schema.nodes.heading, { level: level - 1 })(state, dispatch);
    }
    if (schema.nodes.paragraph) {
      return setBlockType(schema.nodes.paragraph)(state, dispatch);
    }
  }

  // 3. 列表项首行行首退格：任务项 → 普通列表项 → 退出列表
  if ($from.parentOffset === 0 && parent.type.name === "paragraph") {
    for (let d = $from.depth - 1; d >= 1; d -= 1) {
      const ancestor = $from.node(d);
      if (ancestor.type.name === "list_item") {
        // 仅处理列表项的第一个段落
        if ($from.index(d) !== 0) break;
        if (ancestor.attrs.checked != null) {
          if (!dispatch) return true;
          dispatch(
            state.tr.setNodeMarkup($from.before(d), undefined, {
              ...ancestor.attrs,
              checked: null,
            }),
          );
          return true;
        }
        if (schema.nodes.list_item && liftListItem(schema.nodes.list_item)(state, dispatch)) {
          return true;
        }
        break;
      }
      if (ancestor.type.name === "blockquote") {
        if ($from.index(d) === 0 && lift(state, dispatch)) {
          return true;
        }
        break;
      }
    }
  }

  // 4. 行内格式起始边界退格：若光标紧贴激活格式左边缘，解包该行内格式（模拟删除前导 `**`）
  if (selection instanceof TextSelection && selection.$cursor && parent.isTextblock) {
    const caret = selection.$cursor;
    const active = findActiveMarkContext(parent, caret.pos, caret.start());
    if (active) {
      const openingSpan = [...active.spans]
        .reverse()
        .find((span) => span.from === caret.pos && span.mark.type.name !== "link");
      if (openingSpan) {
        // 仅当光标左侧不带有同一 mark 时才视为“退格删除开启定界符”
        const nodeBefore = caret.nodeBefore;
        const leftHasSame = Boolean(
          nodeBefore?.isText && nodeBefore.marks.some((m) => m.type === openingSpan.mark.type),
        );
        if (!leftHasSame) {
          if (!dispatch) return true;
          const tr = state.tr
            .removeMark(openingSpan.from, openingSpan.to, openingSpan.mark.type)
            .setStoredMarks([]);
          dispatch(tr);
          return true;
        }
      }
    }
  }

  return false;
};

/* ---------- Tab / Shift+Tab（代码块多行缩进、表格自动增行、列表嵌套） ---------- */

function handleCodeBlockTab(unindent: boolean): Command {
  return (state, dispatch) => {
    const { selection } = state;
    const { $from, $to } = selection;
    if ($from.parent.type.name !== "code_block" || $from.parent !== $to.parent) return false;
    const contentStart = $from.start();
    const code = $from.parent.textContent;
    const result = indentCodeSelection(code, $from.parentOffset, $to.parentOffset, unindent);
    if (
      result.text === code &&
      result.from === $from.parentOffset &&
      result.to === $to.parentOffset
    ) {
      return true;
    }
    if (dispatch) {
      const tr = state.tr.replaceWith(
        contentStart,
        contentStart + code.length,
        result.text ? state.schema.text(result.text) : [],
      );
      tr.setSelection(
        TextSelection.create(tr.doc, contentStart + result.from, contentStart + result.to),
      );
      dispatch(tr.scrollIntoView());
    }
    return true;
  };
}

export function handleSmartTab(unindent: boolean): Command {
  return (state, dispatch) => {
    if (handleCodeBlockTab(unindent)(state, dispatch)) return true;

    if (isInTable(state)) {
      if (!unindent && isAtLastTableCell(state)) {
        return addTableRow("after", 0)(state, dispatch);
      }
      return goToNextCell(unindent ? -1 : 1)(state, dispatch);
    }

    const listItemType = state.schema.nodes.list_item;
    if (listItemType) {
      if (
        unindent
          ? liftListItem(listItemType)(state, dispatch)
          : sinkListItem(listItemType)(state, dispatch)
      ) {
        return true;
      }
    }

    return false;
  };
}

/* ---------- 方向键自然脱离行内格式边界 ---------- */

function escapeInlineMarkEdge(direction: "left" | "right"): Command {
  return (state, dispatch) => {
    const { selection } = state;
    if (!(selection instanceof TextSelection) || !selection.$cursor) return false;
    const caret = selection.$cursor;
    const parent = caret.parent;
    if (!parent.isTextblock || parent.type.name === "code_block") return false;

    const active = findActiveMarkContext(parent, caret.pos, caret.start());
    if (!active) return false;

    if (direction === "right" && caret.pos === active.outerTo) {
      // 若此时处于段落末尾且 storedMarks 仍激活，按一次右方向键脱离格式（清掉 storedMarks）
      const isAtParentEnd = caret.parentOffset === parent.content.size;
      const hasStored =
        state.storedMarks === null
          ? Boolean(caret.nodeBefore?.marks.length)
          : state.storedMarks.length > 0;
      if (isAtParentEnd && hasStored) {
        if (dispatch) dispatch(state.tr.setStoredMarks([]));
        return true;
      }
    }

    if (direction === "left" && caret.pos === active.outerFrom) {
      const isAtParentStart = caret.parentOffset === 0;
      const hasStored = Boolean(state.storedMarks && state.storedMarks.length > 0);
      if (isAtParentStart && hasStored) {
        if (dispatch) dispatch(state.tr.setStoredMarks([]));
        return true;
      }
    }

    return false;
  };
}

/* ---------- 代码块作用域内 Mod+A（首次全选代码，二次全选全文） ---------- */

const scopedSelectAll: Command = (state, dispatch) => {
  const { selection } = state;
  const { $from, $to } = selection;
  if ($from.parent.type.name !== "code_block" || $from.parent !== $to.parent) return false;
  const start = $from.start();
  const end = $from.end();
  if (selection.from === start && selection.to === end) {
    return false;
  }
  if (dispatch) {
    dispatch(state.tr.setSelection(TextSelection.create(state.doc, start, end)));
  }
  return true;
};

/* ---------- 构造 MarkText Keymap 插件 ---------- */

export function createMarkTextKeymapPlugin(callbacks: MarkTextInteractionCallbacks = {}): Plugin {
  return keymap({
    Enter: handleSmartEnter,
    Backspace: handleSmartBackspace,
    Tab: handleSmartTab(false),
    "Shift-Tab": handleSmartTab(true),
    ArrowRight: escapeInlineMarkEdge("right"),
    ArrowLeft: escapeInlineMarkEdge("left"),
    "Mod-a": scopedSelectAll,
    "Mod-Enter": (state, dispatch) => {
      const { $from } = state.selection;
      if ($from.parent.type.name === "code_block") {
        return exitBlockBelow(state, dispatch, $from.depth);
      }
      if (isInTable(state)) {
        return addTableRow("after", 0)(state, dispatch);
      }
      return false;
    },
    "Shift-Enter": (state, dispatch) => {
      const { $from } = state.selection;
      if ($from.parent.type.name === "code_block") {
        return exitBlockBelow(state, dispatch, $from.depth);
      }
      if (isInTable(state) && state.schema.nodes.hardbreak) {
        if (dispatch) {
          dispatch(
            state.tr.replaceSelectionWith(state.schema.nodes.hardbreak.create()).scrollIntoView(),
          );
        }
        return true;
      }
      return false;
    },
    "Mod-Shift-Enter": (state, dispatch) => {
      if (isInTable(state)) {
        const found = findTable(state.selection.$from);
        if (found) return exitBlockBelow(state, dispatch, found.depth);
      }
      return false;
    },
    "Mod-0": (state, dispatch) => {
      const paragraph = state.schema.nodes.paragraph;
      return paragraph ? setBlockType(paragraph)(state, dispatch) : false;
    },
    "Mod-1": toggleHeadingLevel(1),
    "Mod-2": toggleHeadingLevel(2),
    "Mod-3": toggleHeadingLevel(3),
    "Mod-4": toggleHeadingLevel(4),
    "Mod-5": toggleHeadingLevel(5),
    "Mod-6": toggleHeadingLevel(6),
    "Mod-=": adjustHeadingLevel(1),
    "Mod--": adjustHeadingLevel(-1),
    "Mod-`": (state, dispatch) => {
      const code = state.schema.marks.inlineCode;
      return code ? toggleMark(code)(state, dispatch) : false;
    },
    "Mod-Shift-x": (state, dispatch) => {
      const strike = state.schema.marks.strike_through;
      return strike ? toggleMark(strike)(state, dispatch) : false;
    },
    "Alt-Shift-5": (state, dispatch) => {
      const strike = state.schema.marks.strike_through;
      return strike ? toggleMark(strike)(state, dispatch) : false;
    },
    "Mod-\\": clearInlineFormatting(),
    "Mod-Shift-d": duplicateBlockAt(),
    "Alt-ArrowUp": moveTopLevelBlock(-1),
    "Alt-ArrowDown": moveTopLevelBlock(1),
    "Mod-Shift-q": (state, dispatch) => {
      const quote = state.schema.nodes.blockquote;
      if (!quote) return false;
      const { $from } = state.selection;
      for (let d = $from.depth; d > 0; d -= 1) {
        if ($from.node(d).type === quote) return lift(state, dispatch);
      }
      return wrapIn(quote)(state, dispatch);
    },
    "Mod-Shift-c": (state, dispatch) => {
      const { code_block, paragraph } = state.schema.nodes;
      if (!code_block || !paragraph) return false;
      if (state.selection.$from.parent.type === code_block) {
        return setBlockType(paragraph)(state, dispatch);
      }
      return setBlockType(code_block)(state, dispatch);
    },
    "Mod-k": (state, _dispatch, view) => {
      if (!view) return false;
      const link = state.schema.marks.link;
      if (!link) return false;
      const { selection } = state;
      if (selection instanceof TextSelection && selection.$cursor) {
        const caret = selection.$cursor;
        const active = findActiveMarkContext(caret.parent, caret.pos, caret.start());
        const linkSpan = active?.spans.find((span) => span.mark.type === link);
        if (linkSpan) {
          callbacks.onRequestLinkEdit?.(view, linkSpan.from, linkSpan.to);
          return true;
        }
        callbacks.onRequestLinkEdit?.(view, caret.pos, caret.pos);
        return true;
      }
      if (!selection.empty) {
        callbacks.onRequestLinkEdit?.(view, selection.from, selection.to);
        return true;
      }
      return false;
    },
  });
}

/* ---------- 实时 Markdown 行内转换规则（CJK 友好 + 自动退出 Mark） ---------- */

export function createMarkTextInputRulesPlugin(): Plugin {
  return inputRules({
    rules: [
      // 粗体：**text** 或 __text__（允许包含下划线变量名、无缝支持中文）
      new InputRule(/(?:^|[^*\\])\*\*([^*\n]+?)\*\*$/, (state, match, start, end) => {
        const strong = state.schema.marks.strong;
        const inner = match[1];
        if (!strong || !inner || state.selection.$from.parent.type.name === "code_block")
          return null;
        const leading = match[0].startsWith("**") ? 0 : 1;
        return state.tr
          .replaceWith(start + leading, end, state.schema.text(inner, [strong.create()]))
          .setStoredMarks([]);
      }),
      new InputRule(/(?:^|[^_\\])__([^_\n]+?)__$/, (state, match, start, end) => {
        const strong = state.schema.marks.strong;
        const inner = match[1];
        if (!strong || !inner || state.selection.$from.parent.type.name === "code_block")
          return null;
        const leading = match[0].startsWith("__") ? 0 : 1;
        return state.tr
          .replaceWith(start + leading, end, state.schema.text(inner, [strong.create()]))
          .setStoredMarks([]);
      }),
      // 斜体：*text*（跳过 **bold* 未闭合前导星号，转换后立即脱离 emphasis）
      new InputRule(/(?:^|[^*\\])\*([^*\n]+?)\*$/, (state, match, start, end) => {
        const emphasis = state.schema.marks.emphasis;
        const inner = match[1];
        if (!emphasis || !inner || state.selection.$from.parent.type.name === "code_block") {
          return null;
        }
        const leading = match[0].startsWith("*") ? 0 : 1;
        const openPos = start + leading;
        if (openPos > 1) {
          const charBefore = state.doc.textBetween(openPos - 1, openPos);
          if (charBefore === "*") return null;
        }
        return state.tr
          .replaceWith(openPos, end, state.schema.text(inner, [emphasis.create()]))
          .setStoredMarks([]);
      }),
      // 删除线：~~text~~
      new InputRule(/(?:^|[^~\\])~~([^~\n]+?)~~$/, (state, match, start, end) => {
        const strike = state.schema.marks.strike_through;
        const inner = match[1];
        if (!strike || !inner || state.selection.$from.parent.type.name === "code_block")
          return null;
        const leading = match[0].startsWith("~~") ? 0 : 1;
        return state.tr
          .replaceWith(start + leading, end, state.schema.text(inner, [strike.create()]))
          .setStoredMarks([]);
      }),
      // 行内代码：`code`（输入闭合反引号即转换并自动脱离 inlineCode）
      new InputRule(/(?:^|[^`\\])`([^`\n]+?)`$/, (state, match, start, end) => {
        const inlineCode = state.schema.marks.inlineCode;
        const inner = match[1];
        if (!inlineCode || !inner || state.selection.$from.parent.type.name === "code_block") {
          return null;
        }
        const leading = match[0].startsWith("`") ? 0 : 1;
        return state.tr
          .replaceWith(start + leading, end, state.schema.text(inner, [inlineCode.create()]))
          .setStoredMarks([]);
      }),
      // 任务列表：支持 `- [ ] `、`- [] `、`[ ] `、`[x] `
      new InputRule(/^(?:-\s*)?\[(?<checked>x|X|\s*)\]\s$/, (state, match, start, end) => {
        const pos = state.doc.resolve(start);
        let depth = pos.depth;
        while (depth > 0 && pos.node(depth).type.name !== "list_item") {
          depth -= 1;
        }
        const listItem = depth > 0 ? pos.node(depth) : null;
        const checked = (match.groups?.checked ?? "").toLowerCase() === "x";
        if (listItem) {
          if (listItem.attrs.checked != null || match[0].startsWith("-")) return null;
          return state.tr.deleteRange(start, end).setNodeMarkup(pos.before(depth), undefined, {
            ...listItem.attrs,
            checked,
          });
        }
        if (!match[0].startsWith("-")) return null;
        const paragraph = pos.parent;
        if (paragraph.type.name !== "paragraph" || start !== pos.start(pos.depth)) return null;
        const bulletListType = state.schema.nodes.bullet_list;
        const listItemType = state.schema.nodes.list_item;
        if (!bulletListType || !listItemType) return null;
        const tr = state.tr.deleteRange(start, end);
        const mapped = tr.doc.resolve(tr.mapping.map(start));
        const range = mapped.blockRange(mapped);
        if (!range) return null;
        return tr.wrap(range, [
          { type: bulletListType },
          { type: listItemType, attrs: { checked } },
        ]);
      }),
      // 行内链接：[文字](url)
      new InputRule(
        /(?<!!)\[([^\]]+)\]\(([^)\s]+)(?:\s+"([^"]+)")?\)$/,
        (state, match, start, end) => {
          const label = match[1];
          const href = match[2];
          const title = match[3] ?? null;
          const linkMark = state.schema.marks.link;
          if (
            !label ||
            !href ||
            !linkMark ||
            state.selection.$from.parent.type.name === "code_block"
          ) {
            return null;
          }
          const mark = linkMark.create({ href, title });
          return state.tr
            .replaceWith(start, end, state.schema.text(label, [mark]))
            .setStoredMarks([]);
        },
      ),
      // 围栏代码块输入空格触发（补充支持 c++ / c# / python3 / 大写等语言名）
      new InputRule(/^(?:`{3,}|~{3,})([^\s`~]+)\s$/, (state, match, start, end) => {
        const $start = state.doc.resolve(start);
        if ($start.parent.type.name !== "paragraph" || start !== $start.start()) return null;
        const codeBlock = state.schema.nodes.code_block;
        if (!codeBlock) return null;
        const language = (match[1] ?? "").trim();
        return state.tr.delete(start, end).setBlockType(start, start, codeBlock, { language });
      }),
    ],
  });
}

/* ---------- 智能输入（标题 `#` 升级、选区包裹、代码块符号配对、智能粘贴） ---------- */

const TEXT_WRAP_PAIRS: Readonly<Record<string, string>> = {
  "(": ")",
  "{": "}",
  '"': '"',
  "'": "'",
  "（": "）",
  "【": "】",
  "《": "》",
};

const SMART_INPUT_KEY = new PluginKey("sol-marktext-smart-input");

export function createMarkTextSmartInputPlugin(
  callbacks: MarkTextInteractionCallbacks = {},
): Plugin {
  return new Plugin({
    key: SMART_INPUT_KEY,
    props: {
      handleTextInput(view, from, to, text) {
        const { state } = view;
        const $from = state.doc.resolve(from);
        const parent = $from.parent;

        // 1. 标题行首输入 `#` 直接提升标题等级（H1→H2→...→H6）
        if (
          text === "#" &&
          from === to &&
          parent.type.name === "heading" &&
          $from.parentOffset === 0
        ) {
          const level = Number(parent.attrs.level ?? 1);
          if (level < 6 && state.schema.nodes.heading) {
            setBlockType(state.schema.nodes.heading, { level: level + 1 })(state, view.dispatch);
            return true;
          }
        }

        // 2. 代码块内：成对符号自动补全 & 跳过闭合符号 & 选区包裹
        if (parent.type.name === "code_block") {
          const closing = CODE_AUTO_PAIRS[text];
          if (closing) {
            if (from < to) {
              const selected = state.doc.textBetween(from, to);
              const tr = state.tr.replaceWith(
                from,
                to,
                state.schema.text(`${text}${selected}${closing}`),
              );
              tr.setSelection(TextSelection.create(tr.doc, from + 1, to + 1));
              view.dispatch(tr);
              return true;
            }
            const nextChar = parent.textContent[$from.parentOffset] ?? "";
            // 引号类若紧挨着相同闭合符号，直接跳过
            if (text === closing && nextChar === closing) {
              view.dispatch(state.tr.setSelection(TextSelection.create(state.doc, from + 1)));
              return true;
            }
            // 仅在光标后是空白、闭合符或行尾时自动配对，避免干扰正常编辑
            if (!nextChar || /[\s)\]}'",;.]/.test(nextChar)) {
              const tr = state.tr.insertText(`${text}${closing}`, from, to);
              tr.setSelection(TextSelection.create(tr.doc, from + 1));
              view.dispatch(tr);
              return true;
            }
          }
          if (from === to && Object.values(CODE_AUTO_PAIRS).includes(text)) {
            const nextChar = parent.textContent[$from.parentOffset] ?? "";
            if (nextChar === text) {
              view.dispatch(state.tr.setSelection(TextSelection.create(state.doc, from + 1)));
              return true;
            }
          }
          return false;
        }

        // 3. 选中文本时按键包裹（MarkText / VSCode 级手感）
        if (from < to && text.length === 1) {
          if (text === "*" && state.schema.marks.emphasis) {
            toggleMark(state.schema.marks.emphasis)(state, view.dispatch);
            return true;
          }
          if (text === "~" && state.schema.marks.strike_through) {
            toggleMark(state.schema.marks.strike_through)(state, view.dispatch);
            return true;
          }
          if (text === "`" && state.schema.marks.inlineCode) {
            toggleMark(state.schema.marks.inlineCode)(state, view.dispatch);
            return true;
          }
          if (text === "[" && state.schema.marks.link) {
            callbacks.onRequestLinkEdit?.(view, from, to);
            return true;
          }
          const wrapClose = TEXT_WRAP_PAIRS[text];
          if (wrapClose) {
            const tr = state.tr.insertText(wrapClose, to).insertText(text, from);
            tr.setSelection(TextSelection.create(tr.doc, from + 1, to + 1));
            view.dispatch(tr);
            return true;
          }
        }

        return false;
      },

      handlePaste(view, event) {
        const clipboardData = event.clipboardData;
        if (!clipboardData) return false;
        const plain = clipboardData.getData("text/plain");
        if (!plain) return false;

        const { state } = view;
        const { selection } = state;

        // 1. 代码块内粘贴：纯文本直入，绝不引入富文本节点
        if (selection.$from.parent.type.name === "code_block") {
          const normalized = plain.replace(/\r\n?/g, "\n");
          view.dispatch(
            state.tr.insertText(normalized, selection.from, selection.to).scrollIntoView(),
          );
          return true;
        }

        // 2. 选中文本后粘贴 URL：自动转化为链接
        const trimmed = plain.trim();
        if (
          !selection.empty &&
          /^https?:\/\/\S+$/i.test(trimmed) &&
          state.schema.marks.link &&
          selection.$from.sameParent(selection.$to)
        ) {
          const tr = state.tr
            .addMark(
              selection.from,
              selection.to,
              state.schema.marks.link.create({ href: trimmed }),
            )
            .setStoredMarks([]);
          view.dispatch(tr);
          return true;
        }

        return false;
      },
    },
  });
}

/* ---------- 表格操作统一导出（供 TableToolbar 调用） ---------- */

export type TableActionKind =
  | "add-row-before"
  | "add-row-after"
  | "add-col-before"
  | "add-col-after"
  | "align-left"
  | "align-center"
  | "align-right"
  | "del-row"
  | "del-col"
  | "del-table";

export function execTableStructureAction(view: EditorView, action: TableActionKind): boolean {
  const { state } = view;
  const dispatchWithHistory = (tr: Transaction): void => {
    view.dispatch(tr);
  };
  switch (action) {
    case "add-row-before":
      return addTableRow("before")(state, dispatchWithHistory);
    case "add-row-after":
      return addTableRow("after")(state, dispatchWithHistory);
    case "add-col-before":
      return addColumnBefore(state, dispatchWithHistory);
    case "add-col-after":
      return addColumnAfter(state, dispatchWithHistory);
    case "align-left":
      return setTableColumnAlignment("left")(state, dispatchWithHistory);
    case "align-center":
      return setTableColumnAlignment("center")(state, dispatchWithHistory);
    case "align-right":
      return setTableColumnAlignment("right")(state, dispatchWithHistory);
    case "del-row":
      return deleteTableRow()(state, dispatchWithHistory);
    case "del-col":
      return deleteColumn(state, dispatchWithHistory);
    case "del-table":
      return deleteTable(state, dispatchWithHistory);
  }
}
