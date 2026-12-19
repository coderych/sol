<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { sol, type InvocationContext, type JsonValue } from "@sol/sdk";
import {
  Button,
  Popover,
  PopoverContent,
  PopoverTrigger,
  ScrollArea,
  Separator,
  Switch,
} from "@sol/ui";
import {
  PhBroom,
  PhCheck,
  PhCopySimple,
  PhList,
  PhLockSimple,
  PhLockSimpleOpen,
  PhPencilSimple,
  PhPlus,
  PhSlidersHorizontal,
  PhSparkle,
  PhX,
} from "@phosphor-icons/vue";
import { evaluateSheet, stripCalcTrigger } from "./lib/expression.js";
import {
  createRow,
  createSampleRows,
  createSheet,
  formatSheetTimestamp,
  isSheetEmpty,
  normalizeStore,
  sheetDisplayTitle,
  sheetPreview,
  SHEETS_KEY,
  type CalcRow,
  type CalcSheet,
} from "./lib/sheets.js";

const PRECISION_OPTIONS = [0, 2, 4, 6] as const;

const context = ref<InvocationContext | null>(null);
const sheets = ref<CalcSheet[]>([createSheet()]);
const activeId = ref<string>(sheets.value[0]!.id);
const selectedRowId = ref<string>(sheets.value[0]!.rows[0]!.id);
const editingNoteId = ref<string | null>(null);
const editingTitleId = ref<string | null>(null);
const titleDraft = ref("");
const precision = ref(4);
const thousands = ref(true);
const locked = ref(false);
const sidebarOpen = ref(true);
const formatOpen = ref(false);
const copiedRowId = ref<string | null>(null);

const rowTextareas = new Map<string, HTMLTextAreaElement>();
const noteInputs = new Map<string, HTMLInputElement>();
const titleInputs = new Map<string, HTMLInputElement>();

let entered = false;
let dirty = false;
let saveTimer: ReturnType<typeof setTimeout> | undefined;
let copiedTimer: ReturnType<typeof setTimeout> | undefined;

const activeSheet = computed<CalcSheet>(() => {
  return sheets.value.find((sheet) => sheet.id === activeId.value) ?? sheets.value[0]!;
});

const evaluation = computed(() => {
  const joined = activeSheet.value.rows.map((row) => row.text.replace(/\r?\n/g, " ")).join("\n");
  return evaluateSheet(joined, {
    precision: precision.value,
    thousands: thousands.value,
  });
});

const selectedRowIndex = computed(() =>
  activeSheet.value.rows.findIndex((row) => row.id === selectedRowId.value),
);

const selectedResult = computed(() => {
  const idx = selectedRowIndex.value;
  return idx >= 0 ? (evaluation.value.lines[idx] ?? null) : null;
});

function callOptions() {
  return context.value
    ? { invocationId: context.value.invocationId, signal: context.value.signal }
    : {};
}

async function notify(message: string, tone: "info" | "success" | "error" = "info") {
  await sol.ui.toast({ message, tone }).catch(() => {});
}

let settingsRevision = 0;
let settingsValues: Record<string, JsonValue> = {};
let hydrating = false;

function readPreferences(values: Record<string, JsonValue>, revision?: number): void {
  if (typeof revision === "number") settingsRevision = revision;
  settingsValues = { ...values };
  precision.value =
    typeof values.precision === "number" ? Math.min(10, Math.max(0, values.precision)) : 4;
  thousands.value = typeof values.thousands === "boolean" ? values.thousands : true;
}

function persistPreferences(patch: { precision?: number; thousands?: boolean }): void {
  const nextValues: Record<string, JsonValue> = { ...settingsValues, ...patch };
  settingsValues = nextValues;
  void sol.settings
    .set(nextValues, { expectedRevision: settingsRevision, ...callOptions() })
    .then((snapshot) => {
      settingsRevision = snapshot.revision;
      settingsValues = { ...snapshot.values };
    })
    .catch((cause) => {
      void notify(
        `保存设置失败：${cause instanceof Error ? cause.message : String(cause)}`,
        "error",
      );
    });
}

function setPrecision(value: number): void {
  precision.value = value;
  persistPreferences({ precision: value });
}

function setThousands(value: boolean): void {
  thousands.value = value;
  persistPreferences({ thousands: value });
}

function scheduleSave(): void {
  if (hydrating) return;
  dirty = true;
  if (!entered) return;
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = undefined;
    void flushSave();
  }, 300);
}

async function flushSave(): Promise<void> {
  if (!dirty) return;
  dirty = false;
  try {
    await sol.storage.set(SHEETS_KEY, {
      activeId: activeId.value,
      sheets: sheets.value.map((sheet) => ({
        id: sheet.id,
        title: sheet.title,
        createdAt: sheet.createdAt,
        updatedAt: sheet.updatedAt,
        rows: sheet.rows.map((row) => ({
          id: row.id,
          text: row.text,
          note: row.note,
        })),
      })),
    });
  } catch (cause) {
    dirty = true;
    void notify(`稿纸保存失败：${cause instanceof Error ? cause.message : String(cause)}`, "error");
  }
}

async function loadSaved(): Promise<boolean> {
  const raw = await sol.storage.get(SHEETS_KEY);
  const loaded = normalizeStore(raw);
  if (loaded) {
    hydrating = true;
    try {
      sheets.value = loaded.sheets;
      activeId.value = loaded.activeId;
      await nextTick();
    } finally {
      hydrating = false;
    }
    return true;
  }
  return false;
}

function autoResize(el: HTMLTextAreaElement): void {
  el.style.height = "auto";
  el.style.height = `${Math.max(32, el.scrollHeight)}px`;
}

function resizeAllTextareas(): void {
  void nextTick(() => {
    for (const el of rowTextareas.values()) {
      autoResize(el);
    }
  });
}

function setRowTextareaRef(id: string, element: unknown): void {
  if (element instanceof HTMLTextAreaElement) {
    rowTextareas.set(id, element);
    autoResize(element);
  } else {
    rowTextareas.delete(id);
  }
}

function setNoteInputRef(id: string, element: unknown): void {
  if (element instanceof HTMLInputElement) noteInputs.set(id, element);
  else noteInputs.delete(id);
}

function setTitleInputRef(id: string, element: unknown): void {
  if (element instanceof HTMLInputElement) titleInputs.set(id, element);
  else titleInputs.delete(id);
}

function startRenameSheet(sheet: CalcSheet): void {
  editingTitleId.value = sheet.id;
  titleDraft.value = sheet.title;
  void nextTick(() => {
    const el = titleInputs.get(sheet.id);
    if (!el) return;
    el.focus();
    el.select();
  });
}

function commitRenameSheet(sheet: CalcSheet): void {
  if (editingTitleId.value !== sheet.id) return;
  sheet.title = titleDraft.value.trim();
  editingTitleId.value = null;
  scheduleSave();
}

function cancelRenameSheet(): void {
  editingTitleId.value = null;
}

function focusRow(id: string, caretAtEnd = true): void {
  selectedRowId.value = id;
  void nextTick(() => {
    const el = rowTextareas.get(id);
    if (!el) return;
    autoResize(el);
    if (locked.value) return;
    el.focus();
    if (caretAtEnd) {
      const end = el.value.length;
      el.setSelectionRange(end, end);
    }
  });
}

function focusNote(id: string): void {
  if (locked.value) return;
  selectedRowId.value = id;
  editingNoteId.value = id;
  void nextTick(() => {
    const el = noteInputs.get(id);
    if (!el) return;
    el.focus();
    const end = el.value.length;
    el.setSelectionRange(end, end);
  });
}

function toggleNoteForRow(id: string): void {
  if (locked.value) return;
  if (editingNoteId.value === id) {
    editingNoteId.value = null;
    focusRow(id);
  } else {
    focusNote(id);
  }
}

function handleRowInput(event: Event, row: CalcRow): void {
  const el = event.target as HTMLTextAreaElement;
  // 单块内禁止粘贴硬换行，遇到多行粘贴拆分为多块算式
  if (el.value.includes("\n")) {
    const parts = el.value
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length > 1) {
      const idx = activeSheet.value.rows.findIndex((r) => r.id === row.id);
      row.text = parts[0]!;
      const extra = parts.slice(1).map((text) => createRow(text));
      activeSheet.value.rows.splice(idx + 1, 0, ...extra);
      activeSheet.value.updatedAt = Date.now();
      scheduleSave();
      resizeAllTextareas();
      focusRow(extra[extra.length - 1]!.id);
      return;
    }
    row.text = parts[0] ?? "";
  } else {
    row.text = el.value;
  }
  activeSheet.value.updatedAt = Date.now();
  autoResize(el);
  scheduleSave();
}

function handleRowKeydown(event: KeyboardEvent, row: CalcRow, index: number): void {
  if (locked.value) return;
  const meta = event.metaKey || event.ctrlKey;
  const rows = activeSheet.value.rows;

  if (event.key === "Enter") {
    event.preventDefault();
    const currentResult = evaluation.value.lines[index];
    const carry =
      (meta || event.shiftKey) && currentResult?.kind === "value" ? currentResult.raw : "";
    const nextExisting = rows[index + 1];
    if (!carry && nextExisting && !nextExisting.text.trim() && !nextExisting.note.trim()) {
      focusRow(nextExisting.id);
      return;
    }
    const inserted = createRow(carry);
    rows.splice(index + 1, 0, inserted);
    activeSheet.value.updatedAt = Date.now();
    scheduleSave();
    focusRow(inserted.id);
    return;
  }

  if (event.key === "Backspace" && !row.text && !row.note && rows.length > 1) {
    event.preventDefault();
    rows.splice(index, 1);
    const target = rows[Math.max(0, index - 1)]!;
    activeSheet.value.updatedAt = Date.now();
    scheduleSave();
    focusRow(target.id);
    return;
  }

  if (event.key === "ArrowUp") {
    const el = event.target as HTMLTextAreaElement;
    if (el.selectionStart === 0 && index > 0) {
      event.preventDefault();
      focusRow(rows[index - 1]!.id);
    }
    return;
  }

  if (event.key === "ArrowDown") {
    const el = event.target as HTMLTextAreaElement;
    if (el.selectionEnd === el.value.length && index < rows.length - 1) {
      event.preventDefault();
      focusRow(rows[index + 1]!.id);
    }
    return;
  }

  if (meta && event.key.toLowerCase() === "b") {
    event.preventDefault();
    toggleNoteForRow(row.id);
  }
}

function handleNoteKeydown(event: KeyboardEvent, rowId: string): void {
  if (event.key === "Enter" || event.key === "Escape") {
    event.preventDefault();
    editingNoteId.value = null;
    focusRow(rowId);
  }
}

function handleCanvasBlankClick(): void {
  if (locked.value) return;
  const rows = activeSheet.value.rows;
  const last = rows[rows.length - 1];
  if (last && !last.text.trim() && !last.note.trim()) {
    focusRow(last.id);
    return;
  }
  const added = createRow();
  rows.push(added);
  activeSheet.value.updatedAt = Date.now();
  scheduleSave();
  focusRow(added.id);
}

async function copyText(text: string, label?: string, rowId?: string): Promise<void> {
  if (!text) return;
  try {
    await sol.clipboard.writeText(text, callOptions());
    if (rowId) {
      copiedRowId.value = rowId;
      if (copiedTimer) clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => {
        copiedRowId.value = null;
      }, 1200);
    }
    void notify(label ? `已复制${label}：${text}` : `已复制 ${text}`, "success");
  } catch (cause) {
    void notify(`复制失败：${cause instanceof Error ? cause.message : String(cause)}`, "error");
  }
}

function copySelectedResult(): void {
  const current = selectedResult.value;
  if (!current || current.kind !== "value") {
    void notify("当前行没有可复制的结果", "info");
    return;
  }
  void copyText(current.text, undefined, selectedRowId.value);
}

function copyWholeSheet(): void {
  const lines: string[] = [];
  activeSheet.value.rows.forEach((row, index) => {
    const res = evaluation.value.lines[index];
    const expr = row.text.trim();
    if (!expr && !row.note.trim()) return;
    let line = expr;
    if (res?.kind === "value") {
      line = line ? `${line} = ${res.text}` : `= ${res.text}`;
    }
    if (row.note.trim()) {
      line = line ? `${line}  // ${row.note.trim()}` : `// ${row.note.trim()}`;
    }
    lines.push(line);
  });
  if (!lines.length) {
    void notify("当前稿纸为空", "info");
    return;
  }
  void copyText(lines.join("\n"), "整页稿纸");
}

function createNewSheet(initialRows?: CalcRow[]): void {
  if (!initialRows) {
    // 当前稿纸为空时直接更新其默认名称（时间戳），不重复创建空稿纸
    if (isSheetEmpty(activeSheet.value)) {
      const now = Date.now();
      activeSheet.value.title = "";
      activeSheet.value.updatedAt = now;
      editingNoteId.value = null;
      editingTitleId.value = null;
      locked.value = false;
      scheduleSave();
      focusRow(activeSheet.value.rows[activeSheet.value.rows.length - 1]!.id);
      return;
    }
    // 列表中已有其他空稿纸时复用它并刷新名称，避免堆积多个空稿纸
    const existingEmptyIndex = sheets.value.findIndex((s) => isSheetEmpty(s));
    if (existingEmptyIndex >= 0) {
      const reused = sheets.value.splice(existingEmptyIndex, 1)[0]!;
      reused.title = "";
      reused.updatedAt = Date.now();
      sheets.value.unshift(reused);
      activeId.value = reused.id;
      editingNoteId.value = null;
      editingTitleId.value = null;
      locked.value = false;
      scheduleSave();
      resizeAllTextareas();
      focusRow(reused.rows[reused.rows.length - 1]!.id);
      return;
    }
  }
  const sheet = createSheet(initialRows);
  sheets.value.unshift(sheet);
  activeId.value = sheet.id;
  editingNoteId.value = null;
  editingTitleId.value = null;
  locked.value = false;
  scheduleSave();
  resizeAllTextareas();
  focusRow(sheet.rows[sheet.rows.length - 1]!.id);
}

function selectSheet(id: string): void {
  const target = sheets.value.find((s) => s.id === id);
  if (!target) return;
  activeId.value = id;
  editingNoteId.value = null;
  scheduleSave();
  resizeAllTextareas();
  const last = target.rows[target.rows.length - 1]!;
  focusRow(last.id);
}

async function openConfirm(options: {
  title: string;
  description: string;
  confirmLabel: string;
  onConfirm: () => void;
}): Promise<void> {
  const confirmed = await sol.ui
    .confirm({
      title: options.title,
      message: options.description,
      tone: "destructive",
      confirmLabel: options.confirmLabel,
      cancelLabel: "取消",
    })
    .catch(() => false);
  if (confirmed) {
    options.onConfirm();
  }
}

function performDeleteSheet(id: string): void {
  const latestIndex = sheets.value.findIndex((s) => s.id === id);
  if (latestIndex < 0) return;
  sheets.value.splice(latestIndex, 1);
  if (activeId.value === id) {
    const fallback = sheets.value[Math.max(0, latestIndex - 1)]!;
    activeId.value = fallback.id;
    selectedRowId.value = fallback.rows[fallback.rows.length - 1]!.id;
  }
  scheduleSave();
  resizeAllTextareas();
}

function deleteSheet(id: string): void {
  if (sheets.value.length <= 1) {
    clearCurrentSheet();
    return;
  }
  const index = sheets.value.findIndex((s) => s.id === id);
  if (index < 0) return;
  const target = sheets.value[index]!;
  if (!isSheetEmpty(target)) {
    openConfirm({
      title: "删除稿纸",
      description: `稿纸「${sheetDisplayTitle(target)}」包含计算内容，删除后无法恢复，确定继续？`,
      confirmLabel: "删除",
      onConfirm: () => performDeleteSheet(id),
    });
    return;
  }
  performDeleteSheet(id);
}

function performClearCurrentSheet(): void {
  const fresh = createRow();
  activeSheet.value.rows = [fresh];
  activeSheet.value.updatedAt = Date.now();
  editingNoteId.value = null;
  scheduleSave();
  focusRow(fresh.id);
}

function clearCurrentSheet(): void {
  if (!activeSheet.value.rows.some((r) => r.text.trim() || r.note.trim())) return;
  openConfirm({
    title: "清空当前稿纸",
    description: "当前稿纸的所有算式与备注将被清空，确定继续？",
    confirmLabel: "清空",
    onConfirm: performClearCurrentSheet,
  });
}

function insertSample(): void {
  formatOpen.value = false;
  const sample = createSampleRows();
  if (!activeSheet.value.rows.some((r) => r.text.trim() || r.note.trim())) {
    activeSheet.value.rows = sample;
    activeSheet.value.updatedAt = Date.now();
    scheduleSave();
    resizeAllTextareas();
    focusRow(sample[sample.length - 1]!.id);
    return;
  }
  createNewSheet(sample);
}

function handleGlobalKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented) return;
  const meta = event.metaKey || event.ctrlKey;
  if (!meta) return;
  const key = event.key.toLowerCase();
  if (key === "n") {
    event.preventDefault();
    createNewSheet();
  } else if (key === "r") {
    event.preventDefault();
    void clearCurrentSheet();
  } else if (key === "b" && selectedRowId.value) {
    event.preventDefault();
    toggleNoteForRow(selectedRowId.value);
  } else if (key === "c") {
    const target = event.target;
    const hasInputSelection =
      (target instanceof HTMLTextAreaElement || target instanceof HTMLInputElement) &&
      target.selectionStart !== target.selectionEnd;
    const selection = window.getSelection()?.toString();
    if (hasInputSelection || selection) return;
    event.preventDefault();
    copySelectedResult();
  }
}

watch([sheets, activeId], scheduleSave, { deep: true });

const unsubscribers: Array<() => void> = [];

onMounted(async () => {
  unsubscribers.push(
    sol.lifecycle.onEnter(async (next) => {
      context.value = next;
      entered = false;
      try {
        const snapshot = await sol.settings.get<Record<string, JsonValue>>({
          invocationId: next.invocationId,
          signal: next.signal,
        });
        readPreferences(snapshot.values, snapshot.revision);
        const loaded = await loadSaved();
        if (!loaded) {
          hydrating = true;
          try {
            const fresh = createSheet();
            sheets.value = [fresh];
            activeId.value = fresh.id;
            await nextTick();
          } finally {
            hydrating = false;
          }
        }

        const rawIncoming =
          next.input?.kind === "text" && next.input.text.trim() ? next.input.text : next.query;
        const incoming = stripCalcTrigger(rawIncoming);

        let targetRow = activeSheet.value.rows[activeSheet.value.rows.length - 1]!;
        if (incoming) {
          const rows = activeSheet.value.rows;
          const lastNonEmpty = [...rows].reverse().find((r) => r.text.trim());
          if (lastNonEmpty?.text.trim() === incoming) {
            targetRow = lastNonEmpty;
          } else if (!targetRow.text.trim() && !targetRow.note.trim()) {
            targetRow.text = incoming;
            activeSheet.value.updatedAt = Date.now();
            dirty = true;
          } else {
            const added = createRow(incoming);
            rows.push(added);
            targetRow = added;
            activeSheet.value.updatedAt = Date.now();
            dirty = true;
          }
        }

        resizeAllTextareas();
        focusRow(targetRow.id);
      } catch (cause) {
        void notify(
          `加载稿纸失败：${cause instanceof Error ? cause.message : String(cause)}`,
          "error",
        );
      } finally {
        entered = true;
        if (dirty) scheduleSave();
      }
    }),
    sol.settings.onChange((snapshot) => readPreferences(snapshot.values, snapshot.revision)),
  );
  window.addEventListener("keydown", handleGlobalKeydown);
  await sol.commands.ready();
});

onBeforeUnmount(() => {
  for (const unsubscribe of unsubscribers) unsubscribe();
  window.removeEventListener("keydown", handleGlobalKeydown);
  if (saveTimer) clearTimeout(saveTimer);
  if (copiedTimer) clearTimeout(copiedTimer);
  void flushSave();
});
</script>

<template>
  <div class="flex h-full min-h-0 bg-background text-foreground">
    <!-- 左侧主稿纸区：逐块算式 + 底部居中工具栏 -->
    <div class="flex min-h-0 min-w-0 flex-1 flex-col">
      <ScrollArea type="hover" :horizontal="false" class="min-h-0 flex-1" aria-label="计算稿纸">
        <div class="flex min-h-full flex-col">
          <div
            v-for="(row, index) in activeSheet.rows"
            :key="row.id"
            class="group/row relative border-b border-border-subtle px-5 py-3.5 transition-[background-color,box-shadow] duration-[110ms]"
            :class="
              row.id === selectedRowId
                ? 'bg-card shadow-[var(--shadow-xs)]'
                : 'bg-background hover:bg-hover-background/60'
            "
            @click="focusRow(row.id, false)"
          >
            <!-- 上方：大字号自由换行公式输入框 -->
            <textarea
              :ref="(el) => setRowTextareaRef(row.id, el)"
              :value="row.text"
              rows="1"
              :readonly="locked"
              spellcheck="false"
              autocomplete="off"
              placeholder="计算公式"
              :aria-label="`第 ${index + 1} 行计算公式`"
              class="calc-formula-input block w-full resize-none overflow-hidden bg-transparent text-[22px] leading-[1.35] text-foreground outline-none placeholder:text-muted-foreground/55"
              @focus="selectedRowId = row.id"
              @input="handleRowInput($event, row)"
              @keydown="handleRowKeydown($event, row, index)"
            />

            <!-- 下方：左备注胶囊 + 右等号大字号结果 -->
            <div class="mt-2 flex items-end justify-between gap-4">
              <div class="flex min-w-0 items-center">
                <input
                  v-if="editingNoteId === row.id"
                  :ref="(el) => setNoteInputRef(row.id, el)"
                  v-model="row.note"
                  class="h-6 w-52 max-w-full rounded-md border border-border bg-secondary px-2 py-0 text-xs leading-6 text-foreground outline-none placeholder:text-muted-foreground"
                  placeholder="输入备注，Enter 确认"
                  @click.stop
                  @keydown="handleNoteKeydown($event, row.id)"
                  @blur="editingNoteId = null"
                />
                <button
                  v-else-if="row.note.trim()"
                  type="button"
                  class="inline-flex h-6 max-w-[18rem] items-center rounded-md border border-border bg-secondary px-2 text-xs font-medium leading-none text-secondary-foreground transition-colors hover:bg-accent"
                  title="点击编辑备注（Ctrl/Cmd+B）"
                  @click.stop="focusNote(row.id)"
                >
                  <span class="truncate">{{ row.note }}</span>
                </button>
                <button
                  v-else-if="!locked"
                  type="button"
                  class="inline-flex size-6 items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-hover-background hover:text-foreground group-hover/row:opacity-100 focus-visible:opacity-100"
                  title="添加备注（Ctrl/Cmd+B）"
                  aria-label="添加备注"
                  @click.stop="focusNote(row.id)"
                >
                  <PhPencilSimple class="size-3.5" aria-hidden="true" />
                </button>
              </div>

              <div class="flex shrink-0 items-baseline gap-2">
                <span
                  class="select-none text-[26px] font-light leading-none transition-colors"
                  :class="
                    row.id === selectedRowId ? 'text-foreground/70' : 'text-muted-foreground/55'
                  "
                >
                  =
                </span>
                <button
                  v-if="evaluation.lines[index]?.kind === 'value'"
                  type="button"
                  class="calc-result-number group inline-flex items-baseline gap-1.5 rounded-md px-1.5 -mr-1.5 text-right text-[28px] font-medium tracking-[-0.02em] leading-none text-foreground transition-colors hover:bg-hover-background"
                  :title="
                    evaluation.lines[index]?.rmb
                      ? `${evaluation.lines[index]?.text}（${evaluation.lines[index]?.rmb}），点击复制`
                      : `${evaluation.lines[index]?.text}，点击复制`
                  "
                  @click.stop="copyText(evaluation.lines[index]!.text, undefined, row.id)"
                >
                  <PhCheck
                    v-if="copiedRowId === row.id"
                    class="size-4 self-center text-emerald-600 dark:text-emerald-400"
                    aria-hidden="true"
                  />
                  <span>{{ evaluation.lines[index]?.text }}</span>
                </button>
                <span
                  v-else-if="evaluation.lines[index]?.kind === 'error'"
                  class="max-w-[14rem] truncate text-xs text-destructive"
                  :title="evaluation.lines[index]?.error"
                >
                  {{ evaluation.lines[index]?.error }}
                </span>
              </div>
            </div>
          </div>

          <!-- 下方留白区：点击快速新建/聚焦末行 -->
          <div class="min-h-16 flex-1 cursor-text" @click="handleCanvasBlankClick" />
        </div>
      </ScrollArea>

      <!-- 底部居中图标工具栏（贴合 uTools 计算稿纸底部风格） -->
      <div
        class="relative flex h-11 shrink-0 items-center justify-center border-t border-border-subtle bg-sidebar/75 px-4"
      >
        <div class="flex items-center gap-1">
          <!-- 格式、汇总与语法说明 -->
          <Popover v-model:open="formatOpen">
            <PopoverTrigger as-child>
              <Button
                variant="ghost"
                size="icon-sm"
                class="h-8 w-8 text-muted-foreground hover:text-foreground"
                title="格式设置与汇总"
                aria-label="格式设置与汇总"
              >
                <PhSlidersHorizontal class="size-4" />
              </Button>
            </PopoverTrigger>
            <PopoverContent align="center" side="top" class="w-72 p-3 text-xs">
              <div class="space-y-3">
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">小数位数</span>
                  <div class="flex items-center gap-1">
                    <Button
                      v-for="opt in PRECISION_OPTIONS"
                      :key="opt"
                      :variant="precision === opt ? 'secondary' : 'ghost'"
                      size="xs"
                      class="h-6 min-w-7 px-1.5 font-mono text-[11px]"
                      @click="setPrecision(opt)"
                    >
                      {{ opt }}
                    </Button>
                  </div>
                </div>

                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">千分位分隔</span>
                  <Switch
                    :model-value="thousands"
                    size="sm"
                    aria-label="千分位分隔"
                    @update:model-value="setThousands"
                  />
                </div>

                <template
                  v-if="
                    evaluation.totalText || (selectedResult?.kind === 'value' && selectedResult.rmb)
                  "
                >
                  <Separator />
                  <div class="space-y-1">
                    <Button
                      v-if="evaluation.totalText"
                      variant="ghost"
                      size="sm"
                      class="h-7 w-full justify-between px-1.5 text-xs font-normal"
                      @click="copyText(evaluation.totalText, '总计')"
                    >
                      <span class="text-muted-foreground">本页总计</span>
                      <span class="font-mono font-medium tabular-nums text-foreground">
                        {{ evaluation.totalText }}
                      </span>
                    </Button>
                    <Button
                      v-if="selectedResult?.kind === 'value' && selectedResult.rmb"
                      variant="ghost"
                      size="sm"
                      class="h-7 w-full justify-between gap-2 px-1.5 text-xs font-normal"
                      @click="copyText(selectedResult.rmb, '大写金额')"
                    >
                      <span class="shrink-0 text-muted-foreground">当前大写</span>
                      <span class="truncate text-foreground">{{ selectedResult.rmb }}</span>
                    </Button>
                  </div>
                </template>

                <Separator />
                <div class="flex items-center justify-between">
                  <span class="text-[11px] text-muted-foreground">
                    支持变量、%、^、x、函数、合计
                  </span>
                  <Button
                    variant="secondary"
                    size="sm"
                    class="h-6 gap-1 px-2 text-[11px]"
                    @click="insertSample"
                  >
                    <PhSparkle class="size-3" />
                    示例
                  </Button>
                </div>
              </div>
            </PopoverContent>
          </Popover>

          <Separator orientation="vertical" class="mx-1 h-3.5 self-center" />

          <!-- 锁定/解锁编辑 -->
          <Button
            variant="ghost"
            size="icon-sm"
            class="h-8 w-8"
            :class="
              locked
                ? 'bg-accent text-accent-foreground'
                : 'text-muted-foreground hover:text-foreground'
            "
            :title="locked ? '已锁定编辑，点击解锁' : '锁定当前稿纸防止误改'"
            :aria-label="locked ? '解锁编辑' : '锁定编辑'"
            @click="locked = !locked"
          >
            <PhLockSimple v-if="locked" class="size-4" />
            <PhLockSimpleOpen v-else class="size-4" />
          </Button>

          <Separator orientation="vertical" class="mx-1 h-3.5 self-center" />

          <!-- 清空当前稿纸（扫把图标） -->
          <Button
            variant="ghost"
            size="icon-sm"
            class="h-8 w-8 text-muted-foreground hover:text-foreground"
            :disabled="locked || !activeSheet.rows.some((r) => r.text.trim() || r.note.trim())"
            title="清空当前稿纸（Ctrl/Cmd+R）"
            aria-label="清空当前稿纸"
            @click="clearCurrentSheet"
          >
            <PhBroom class="size-4" />
          </Button>

          <Separator orientation="vertical" class="mx-1 h-3.5 self-center" />

          <!-- 复制整页内容 -->
          <Button
            variant="ghost"
            size="icon-sm"
            class="h-8 w-8 text-muted-foreground hover:text-foreground"
            title="复制整页算式与结果"
            aria-label="复制整页内容"
            @click="copyWholeSheet"
          >
            <PhCopySimple class="size-4" />
          </Button>
        </div>

        <!-- 侧边栏折叠时右下角恢复按钮 -->
        <Button
          v-if="!sidebarOpen"
          variant="ghost"
          size="icon-sm"
          class="absolute right-2.5 h-8 w-8 text-muted-foreground hover:text-foreground"
          title="展开历史稿纸栏"
          aria-label="展开历史稿纸栏"
          @click="sidebarOpen = true"
        >
          <PhList class="size-4" />
        </Button>
      </div>
    </div>

    <!-- 右侧历史稿纸栏 -->
    <aside
      v-if="sidebarOpen"
      class="flex w-36 shrink-0 flex-col border-l border-sidebar-border bg-sidebar sm:w-40"
      aria-label="历史稿纸列表"
    >
      <ScrollArea type="hover" :horizontal="false" class="min-h-0 flex-1">
        <div class="space-y-0.5 p-2">
          <div
            v-for="sheet in sheets"
            :key="sheet.id"
            class="group relative flex items-center gap-1 rounded-lg border px-2 py-1.5 transition-[background-color,border-color,box-shadow] duration-[110ms]"
            :class="
              sheet.id === activeId
                ? 'border-border bg-card font-medium text-foreground shadow-[var(--shadow-xs)]'
                : 'border-transparent text-foreground/80 hover:bg-sidebar-accent'
            "
            :title="sheetPreview(sheet)"
          >
            <input
              v-if="editingTitleId === sheet.id"
              :ref="(el) => setTitleInputRef(sheet.id, el)"
              v-model="titleDraft"
              class="h-5 min-w-0 flex-1 rounded bg-background px-1 text-xs text-foreground outline-none"
              :placeholder="formatSheetTimestamp(sheet.updatedAt)"
              @click.stop
              @keydown.enter.prevent="commitRenameSheet(sheet)"
              @keydown.escape.prevent="cancelRenameSheet"
              @blur="commitRenameSheet(sheet)"
            />
            <template v-else>
              <button
                type="button"
                class="min-w-0 flex-1 truncate text-left text-xs tabular-nums"
                @click="selectSheet(sheet.id)"
                @dblclick.stop="startRenameSheet(sheet)"
              >
                {{ sheetDisplayTitle(sheet) }}
              </button>
              <button
                type="button"
                class="flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-muted hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100"
                aria-label="重命名稿纸"
                title="重命名稿纸（也可双击标题）"
                @click.stop="startRenameSheet(sheet)"
              >
                <PhPencilSimple class="size-2.5" />
              </button>
              <button
                v-if="sheets.length > 1"
                type="button"
                class="flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-muted hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100"
                aria-label="删除稿纸"
                title="删除稿纸"
                @click.stop="deleteSheet(sheet.id)"
              >
                <PhX class="size-2.5" />
              </button>
            </template>
          </div>
        </div>
      </ScrollArea>

      <!-- 右下角：+ 新稿纸 胶囊按钮 + 折叠列表按钮 -->
      <div class="flex h-11 shrink-0 items-center gap-1.5 border-t border-border/60 px-2.5">
        <Button
          variant="outline"
          size="sm"
          class="h-8 flex-1 gap-1 rounded-full px-2.5 text-xs font-medium"
          title="新建稿纸（Ctrl/Cmd+N）"
          @click="createNewSheet()"
        >
          <PhPlus class="size-3.5" aria-hidden="true" />
          <span>新稿纸</span>
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          class="h-8 w-8 shrink-0 text-muted-foreground hover:text-foreground"
          title="收起历史稿纸栏"
          aria-label="收起历史稿纸栏"
          @click="sidebarOpen = false"
        >
          <PhList class="size-4" />
        </Button>
      </div>
    </aside>
  </div>
</template>
