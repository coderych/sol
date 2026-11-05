/** 搜索态按键策略；IME 组合期间不执行、不移动、不触发快捷键。 */
import { isLiteralQuery } from "@sol/core";

export interface SearchKeyEventLike {
  key: string;
  code: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  isComposing?: boolean;
  keyCode?: number;
}

export type SearchKeyAction =
  | { type: "ignore" }
  | { type: "escape" }
  | { type: "move"; delta: 1 | -1 }
  | { type: "move-horizontal"; delta: 1 | -1 }
  | { type: "complete" }
  | { type: "execute" }
  | { type: "paste" }
  | { type: "quick"; index: number }
  | { type: "none" };

export function resolveSearchKey(
  event: SearchKeyEventLike,
  composing: boolean,
  query = "",
  spaceToOpen = false,
): SearchKeyAction {
  if (event.isComposing === true || composing || event.keyCode === 229) {
    return { type: "ignore" };
  }
  if (event.key === "Escape") {
    return { type: "escape" };
  }
  if (event.key === "ArrowDown") {
    return { type: "move", delta: 1 };
  }
  if (event.key === "ArrowUp") {
    return { type: "move", delta: -1 };
  }
  if (event.key === "ArrowRight") {
    return { type: "move-horizontal", delta: 1 };
  }
  if (event.key === "ArrowLeft") {
    return { type: "move-horizontal", delta: -1 };
  }
  if (event.key === "Tab" && !event.shiftKey) {
    return { type: "complete" };
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "v") {
    return { type: "paste" };
  }
  if (event.altKey && /^Digit[1-9]$/.test(event.code) && !isLiteralQuery(query)) {
    return { type: "quick", index: Number(event.code.slice(5)) - 1 };
  }
  if (event.key === "Enter") {
    return { type: "execute" };
  }
  if (
    spaceToOpen &&
    event.key === " " &&
    !event.altKey &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.shiftKey
  ) {
    return { type: "execute" };
  }
  return { type: "none" };
}
