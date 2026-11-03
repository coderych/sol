import type { AutoPasteSeconds, ClearSearchIdle, ReturnToSearch } from "@sol/core";

const MINUTE = 60_000;

export const AUTO_PASTE_OPTIONS: readonly AutoPasteSeconds[] = [0, 1, 3, 5, 10];

export const RETURN_TO_SEARCH_OPTIONS: readonly ReturnToSearch[] = [
  "immediate",
  "30s",
  "1m",
  "3m",
  "5m",
  "10m",
  "never",
];

export const CLEAR_SEARCH_IDLE_OPTIONS: readonly ClearSearchIdle[] = [
  "onShow",
  "immediate",
  "1m",
  "2m",
  "3m",
  "5m",
  "10m",
  "never",
];

export function autoPasteWindowMs(value: AutoPasteSeconds): number {
  return value * 1000;
}

/** 返回 null 表示从不自动返回；0 表示窗口隐藏后立即返回。 */
export function returnToSearchDelay(value: ReturnToSearch): number | null {
  switch (value) {
    case "immediate":
      return 0;
    case "30s":
      return 30_000;
    case "1m":
      return MINUTE;
    case "3m":
      return 3 * MINUTE;
    case "5m":
      return 5 * MINUTE;
    case "10m":
      return 10 * MINUTE;
    case "never":
      return null;
  }
}

/** 返回 null 表示不使用空闲计时（唤起时清空或从不）；0 表示隐藏窗口时清空。 */
export function clearSearchIdleDelay(value: ClearSearchIdle): number | null {
  switch (value) {
    case "onShow":
      return null;
    case "immediate":
      return 0;
    case "1m":
      return MINUTE;
    case "2m":
      return 2 * MINUTE;
    case "3m":
      return 3 * MINUTE;
    case "5m":
      return 5 * MINUTE;
    case "10m":
      return 10 * MINUTE;
    case "never":
      return null;
  }
}
