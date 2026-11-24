/**
 * 插件面板窗口级按键到语义动作的桥接。
 *
 * `resolvePluginKey` 只做纯规则判定；这里补齐 DOM 上下文（目标元素、
 * subinput 草稿值）并执行动作，方便 PluginPanel 与单测共用同一套路由。
 */
import { resolvePluginKey, type PluginKeyAction } from "./plugin-keyboard";

export type PluginPanelDirection = "up" | "down" | "left" | "right";

/** 与按键路由保持一致的可编辑/可交互判定；contenteditable="false" 不算可编辑目标。 */
export const EDITABLE_SELECTOR =
  'input,textarea,select,[contenteditable]:not([contenteditable="false"])';
export const INTERACTIVE_SELECTOR =
  "button,a,[role=button],[role=menuitem],[role=option],[role=tab]";

export interface PluginPanelKeyEventLike {
  key: string;
  keyCode: number;
  isComposing: boolean;
  defaultPrevented: boolean;
  repeat: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  /** 事件原始目标；PluginPanel 传入 `event.target instanceof Element` 的判定结果。 */
  target: Element | null;
  preventDefault: () => void;
}

export interface PluginPanelKeyHandlers {
  hasSubInput: () => boolean;
  /** 当前 subinput 草稿：navigate/submit 使用它，而不是可能尚未回传的会话值。 */
  draft: () => string;
  navigate: (direction: PluginPanelDirection, value: string) => void;
  submit: (value: string) => void;
  insertText: (text: string) => void;
  deleteBackward: () => void;
  focusSearch: () => void;
}

/**
 * 解析并执行一次 window 级 keydown。
 *
 * 返回解析出的动作便于调用方/测试观察；已处理的动作都会 preventDefault，
 * 避免焦点移动到 subinput 后浏览器再把同一个字符按默认动作插入一遍。
 */
export function handlePluginPanelKey(
  event: PluginPanelKeyEventLike,
  handlers: PluginPanelKeyHandlers,
): PluginKeyAction {
  const target = event.target;
  const action = resolvePluginKey({
    key: event.key,
    keyCode: event.keyCode,
    isComposing: event.isComposing,
    defaultPrevented: event.defaultPrevented,
    repeat: event.repeat,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    altKey: event.altKey,
    shiftKey: event.shiftKey,
    // 可编辑目标保留原生输入与光标行为；subinput 自身的处理器负责它。
    targetEditable: target !== null && target.closest(EDITABLE_SELECTOR) !== null,
    targetInteractive: target !== null && target.closest(INTERACTIVE_SELECTOR) !== null,
    hasSubInput: handlers.hasSubInput(),
  });

  switch (action.type) {
    case "navigate":
      event.preventDefault();
      handlers.navigate(action.direction, handlers.draft());
      break;
    case "submit":
      event.preventDefault();
      handlers.submit(handlers.draft());
      break;
    case "text":
      event.preventDefault();
      handlers.insertText(action.text);
      break;
    case "delete":
      event.preventDefault();
      handlers.deleteBackward();
      break;
    case "focus":
      handlers.focusSearch();
      break;
    case "none":
      break;
  }
  return action;
}
