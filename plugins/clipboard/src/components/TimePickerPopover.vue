<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Popover, PopoverContent, PopoverTrigger } from "@sol/ui";
import { PhCalendarBlank, PhCaretDown, PhCaretLeft, PhCaretRight, PhX } from "@phosphor-icons/vue";
import {
  formatCustomRangeLabel,
  parseDateTimeRange,
  TIME_FILTER_OPTIONS,
  toDateInputValue,
  type TimeFilter,
  type TimeRange,
} from "../lib/history";

const props = defineProps<{
  filter: TimeFilter;
  customRange: TimeRange;
}>();

const emit = defineEmits<{
  (e: "update:filter", value: TimeFilter): void;
  (e: "update:customRange", value: TimeRange): void;
  (e: "close"): void;
}>();

const open = ref(false);
const viewDate = ref(new Date());
const startDate = ref("");
const endDate = ref("");
const startTime = ref("00:00");
const endTime = ref("23:59");
const pickingEnd = ref(false);

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

const monthLabel = computed(() => {
  const y = viewDate.value.getFullYear();
  const m = viewDate.value.getMonth() + 1;
  return `${y} 年 ${m} 月`;
});

const todayStr = ref(toDateInputValue(Date.now()));

interface CalendarCell {
  dateStr: string;
  day: number;
  inMonth: boolean;
}

const calendarCells = computed<CalendarCell[]>(() => {
  const year = viewDate.value.getFullYear();
  const month = viewDate.value.getMonth();
  const firstDay = new Date(year, month, 1);
  // Monday = 0 .. Sunday = 6
  const startOffset = (firstDay.getDay() + 6) % 7;
  const start = new Date(year, month, 1 - startOffset);
  const cells: CalendarCell[] = [];
  for (let i = 0; i < 42; i++) {
    const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
    cells.push({
      dateStr: toDateInputValue(d.getTime()),
      day: d.getDate(),
      inMonth: d.getMonth() === month,
    });
  }
  return cells;
});

const triggerLabel = computed(() => {
  if (props.filter === "custom") {
    return formatCustomRangeLabel(startDate.value, endDate.value);
  }
  return TIME_FILTER_OPTIONS.find((opt) => opt.id === props.filter)?.shortLabel ?? "时间";
});

const isActive = computed(() => props.filter !== "all");

function syncFromProps(): void {
  if (props.filter === "custom") {
    startDate.value = props.customRange.start ? toDateInputValue(props.customRange.start) : "";
    endDate.value = props.customRange.end ? toDateInputValue(props.customRange.end) : "";
  } else {
    startDate.value = "";
    endDate.value = "";
    startTime.value = "00:00";
    endTime.value = "23:59";
  }
  pickingEnd.value = false;
}

watch(open, (isOpen) => {
  if (isOpen) {
    todayStr.value = toDateInputValue(Date.now());
    syncFromProps();
    const anchor = props.customRange.start ?? Date.now();
    viewDate.value = new Date(anchor);
  } else {
    emit("close");
  }
});

function prevMonth(): void {
  viewDate.value = new Date(viewDate.value.getFullYear(), viewDate.value.getMonth() - 1, 1);
}

function nextMonth(): void {
  viewDate.value = new Date(viewDate.value.getFullYear(), viewDate.value.getMonth() + 1, 1);
}

function applyCustomRange(): void {
  if (!startDate.value && !endDate.value) {
    emit("update:filter", "all");
    emit("update:customRange", {});
    return;
  }
  const range = parseDateTimeRange(startDate.value, startTime.value, endDate.value, endTime.value);
  emit("update:customRange", range);
  emit("update:filter", "custom");
}

function selectDay(dateStr: string): void {
  if (!pickingEnd.value || !startDate.value) {
    startDate.value = dateStr;
    endDate.value = dateStr;
    pickingEnd.value = true;
  } else {
    if (dateStr < startDate.value) {
      endDate.value = startDate.value;
      startDate.value = dateStr;
    } else {
      endDate.value = dateStr;
    }
    pickingEnd.value = false;
  }
  applyCustomRange();
}

function selectPreset(id: Exclude<TimeFilter, "custom">): void {
  emit("update:filter", id);
  if (id === "all") {
    startDate.value = "";
    endDate.value = "";
    emit("update:customRange", {});
  }
  open.value = false;
}

function clearFilter(event: Event): void {
  event.stopPropagation();
  startDate.value = "";
  endDate.value = "";
  startTime.value = "00:00";
  endTime.value = "23:59";
  pickingEnd.value = false;
  emit("update:customRange", {});
  emit("update:filter", "all");
}

function isRangeStart(dateStr: string): boolean {
  return props.filter === "custom" && startDate.value === dateStr;
}

function isRangeEnd(dateStr: string): boolean {
  return props.filter === "custom" && endDate.value === dateStr;
}

function isInRange(dateStr: string): boolean {
  if (props.filter !== "custom" || !startDate.value || !endDate.value) return false;
  return dateStr > startDate.value && dateStr < endDate.value;
}
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child>
      <button
        type="button"
        class="inline-flex h-7 items-center justify-center gap-1 self-center rounded-md text-xs leading-none transition-colors duration-100 focus-visible:bg-hover-background"
        :class="
          isActive
            ? 'bg-muted px-2 font-medium text-foreground'
            : 'w-7 text-muted-foreground hover:bg-hover-background hover:text-foreground'
        "
        :title="isActive ? `时间筛选：${triggerLabel}` : '按时间筛选'"
        aria-label="按时间筛选"
        @click.stop
      >
        <PhCalendarBlank class="size-3.5 shrink-0" aria-hidden="true" />
        <span v-if="isActive" class="max-w-28 truncate leading-none tabular-nums">{{
          triggerLabel
        }}</span>
        <span
          v-if="isActive"
          role="button"
          tabindex="-1"
          class="ml-0.5 inline-flex items-center justify-center rounded p-0.5 text-muted-foreground hover:bg-background/70 hover:text-foreground"
          title="清除时间筛选"
          aria-label="清除时间筛选"
          @click.stop="clearFilter"
        >
          <PhX class="size-3" aria-hidden="true" />
        </span>
      </button>
    </PopoverTrigger>
    <PopoverContent
      align="end"
      :collision-padding="8"
      class="max-h-[calc(100vh-56px)] w-68 overflow-y-auto p-2.5"
      @click.stop
    >
      <div class="space-y-2">
        <!-- 快捷预设 -->
        <div class="grid grid-cols-3 gap-1">
          <button
            v-for="opt in TIME_FILTER_OPTIONS"
            :key="opt.id"
            type="button"
            class="rounded-md px-1.5 py-1 text-center text-[11px] transition-colors"
            :class="
              filter === opt.id
                ? 'bg-primary font-medium text-primary-foreground'
                : 'bg-muted/70 text-muted-foreground hover:bg-muted hover:text-foreground'
            "
            @click="selectPreset(opt.id)"
          >
            {{ opt.label }}
          </button>
        </div>

        <div class="h-px bg-border" />

        <!-- 日历月份导航 -->
        <div class="flex items-center justify-between">
          <button
            type="button"
            class="flex size-5 items-center justify-center rounded-md text-muted-foreground hover:bg-muted hover:text-foreground"
            aria-label="上个月"
            @click="prevMonth"
          >
            <PhCaretLeft class="size-3.5" />
          </button>
          <span class="text-xs font-medium tabular-nums">{{ monthLabel }}</span>
          <button
            type="button"
            class="flex size-5 items-center justify-center rounded-md text-muted-foreground hover:bg-muted hover:text-foreground"
            aria-label="下个月"
            @click="nextMonth"
          >
            <PhCaretRight class="size-3.5" />
          </button>
        </div>

        <!-- 日历网格 -->
        <div class="grid grid-cols-7 text-center">
          <span
            v-for="w in WEEKDAYS"
            :key="w"
            class="py-0.5 text-[10px] font-medium text-muted-foreground"
          >
            {{ w }}
          </span>
          <button
            v-for="cell in calendarCells"
            :key="cell.dateStr"
            type="button"
            class="relative flex h-6 items-center justify-center text-[11px] tabular-nums transition-colors"
            :class="[
              !cell.inMonth ? 'text-muted-foreground/40' : 'text-foreground',
              isRangeStart(cell.dateStr) || isRangeEnd(cell.dateStr)
                ? 'rounded-md bg-primary font-semibold text-primary-foreground'
                : isInRange(cell.dateStr)
                  ? 'bg-primary/15 text-foreground'
                  : 'rounded-md hover:bg-muted',
              cell.dateStr === todayStr && !isRangeStart(cell.dateStr) && !isRangeEnd(cell.dateStr)
                ? 'ring-1 ring-primary/50 ring-inset'
                : '',
            ]"
            @click="selectDay(cell.dateStr)"
          >
            {{ cell.day }}
          </button>
        </div>

        <!-- 精确时间段 -->
        <div class="flex items-center gap-1.5 text-[11px] text-muted-foreground">
          <input
            v-model="startTime"
            type="time"
            aria-label="开始时间"
            class="h-6 min-w-0 flex-1 rounded-md border border-border bg-background px-1.5 text-[11px] text-foreground tabular-nums outline-none focus:border-primary"
            @change="applyCustomRange"
          />
          <span class="shrink-0">至</span>
          <input
            v-model="endTime"
            type="time"
            aria-label="结束时间"
            class="h-6 min-w-0 flex-1 rounded-md border border-border bg-background px-1.5 text-[11px] text-foreground tabular-nums outline-none focus:border-primary"
            @change="applyCustomRange"
          />
        </div>

        <div class="flex items-center justify-between text-[11px]">
          <span class="text-muted-foreground">
            {{ pickingEnd ? "再点一天设为结束日期" : "点击选择单日或区间" }}
          </span>
          <button
            type="button"
            class="rounded-md bg-muted px-2.5 py-0.5 font-medium text-foreground hover:bg-muted/80"
            @click="open = false"
          >
            确定
          </button>
        </div>
      </div>
    </PopoverContent>
  </Popover>
</template>
