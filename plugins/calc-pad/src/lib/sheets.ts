/** 多稿纸数据结构（块式算式行 + 备注 + 右侧时间戳/自定义标题历史）。 */

export interface CalcRow {
  id: string;
  text: string;
  note: string;
}

export interface CalcSheet {
  id: string;
  title: string;
  createdAt: number;
  updatedAt: number;
  rows: CalcRow[];
}

export interface CalcPadStore {
  activeId: string;
  sheets: CalcSheet[];
}

export const SHEETS_KEY = "sheets";

let idSeed = 1;

export function createRow(text = "", note = ""): CalcRow {
  return {
    id: `row-${Date.now().toString(36)}-${(idSeed++).toString(36)}`,
    text,
    note,
  };
}

export function createSheet(initialRows?: CalcRow[], title = ""): CalcSheet {
  const now = Date.now();
  const rows = initialRows && initialRows.length > 0 ? initialRows : [createRow()];
  return {
    id: `sheet-${now.toString(36)}-${(idSeed++).toString(36)}`,
    title,
    createdAt: now,
    updatedAt: now,
    rows,
  };
}

export function createSampleRows(): CalcRow[] {
  return [
    createRow("55+88+7689*543", ""),
    createRow("4270-55+855+5525+88+66+4556+3.25*9825-5875/5+85+5369.55+83.45", "备注说明 ABC"),
    createRow("2^5+888+99x878.467", ""),
    createRow("", ""),
  ];
}

/** 判断稿纸是否为空（无任何算式与备注）。 */
export function isSheetEmpty(sheet: Pick<CalcSheet, "rows">): boolean {
  return !sheet.rows.some((row) => row.text.trim() || row.note.trim());
}

/** 格式化右侧历史列表时间戳，例如 2026/05/21 15:30。 */
export function formatSheetTimestamp(timestamp: number): string {
  const d = new Date(timestamp);
  const year = d.getFullYear();
  const month = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  const hours = String(d.getHours()).padStart(2, "0");
  const minutes = String(d.getMinutes()).padStart(2, "0");
  return `${year}/${month}/${day} ${hours}:${minutes}`;
}

/** 获取稿纸展示标题：优先自定义标题，否则显示时间戳。 */
export function sheetDisplayTitle(sheet: Pick<CalcSheet, "title" | "updatedAt">): string {
  const manual = sheet.title.trim();
  return manual || formatSheetTimestamp(sheet.updatedAt);
}

function normalizeRows(raw: unknown): CalcRow[] | null {
  if (!Array.isArray(raw)) return null;
  const rows: CalcRow[] = [];
  for (const item of raw) {
    if (typeof item !== "object" || item === null) continue;
    const candidate = item as Record<string, unknown>;
    if (typeof candidate.text !== "string") continue;
    rows.push({
      id: typeof candidate.id === "string" && candidate.id ? candidate.id : createRow().id,
      text: candidate.text,
      note: typeof candidate.note === "string" ? candidate.note : "",
    });
  }
  return rows.length ? rows : null;
}

/** 规范化已存储的多稿纸数据。 */
export function normalizeStore(raw: unknown): CalcPadStore | null {
  if (typeof raw !== "object" || raw === null) return null;
  const record = raw as Record<string, unknown>;
  if (!Array.isArray(record.sheets)) return null;
  const sheets: CalcSheet[] = [];
  for (const item of record.sheets) {
    if (typeof item !== "object" || item === null) continue;
    const candidate = item as Record<string, unknown>;
    if (typeof candidate.id !== "string") continue;
    const updatedAt = typeof candidate.updatedAt === "number" ? candidate.updatedAt : Date.now();
    const createdAt = typeof candidate.createdAt === "number" ? candidate.createdAt : updatedAt;
    const title = typeof candidate.title === "string" ? candidate.title : "";
    const rows = normalizeRows(candidate.rows);
    if (!rows) continue;
    sheets.push({
      id: candidate.id,
      title,
      createdAt,
      updatedAt,
      rows,
    });
  }
  if (!sheets.length) return null;
  const activeId =
    typeof record.activeId === "string" && sheets.some((s) => s.id === record.activeId)
      ? record.activeId
      : sheets[0]!.id;
  return { activeId, sheets };
}

/** 为右侧列表项生成悬浮预览文本。 */
export function sheetPreview(sheet: CalcSheet): string {
  const first = sheet.rows.find((row) => row.text.trim() || row.note.trim());
  if (!first) return "空白稿纸（双击可重命名）";
  const text = first.text.trim();
  const note = first.note.trim();
  if (text && note) return `${text}（${note}）`;
  return text || note;
}
