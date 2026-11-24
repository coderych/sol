/**
 * 插件面板窗口级按键路由。
 *
 * 纯函数：把已归一化的按键上下文映射为语义动作，便于单测和复用；
 * 不读取 DOM，也不发送插件消息（由调用方执行动作）。
 */
export type PluginKeyAction =
  | { type: "navigate"; direction: "up" | "down" | "left" | "right" }
  | { type: "submit" }
  | { type: "text"; text: string }
  | { type: "delete" }
  | { type: "focus" }
  | { type: "none" };

export interface PluginKeyInput {
  key: string;
  keyCode: number;
  isComposing: boolean;
  defaultPrevented: boolean;
  repeat: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  targetEditable: boolean;
  targetInteractive: boolean;
  hasSubInput: boolean;
}

// 用 Map 而非对象字面量查表：原型链上的键（constructor/__proto__ 等）不会返回伪方向。
const DIRECTIONS = new Map<string, "up" | "down" | "left" | "right">([
  ["ArrowUp", "up"],
  ["ArrowDown", "down"],
  ["ArrowLeft", "left"],
  ["ArrowRight", "right"],
]);

export function resolvePluginKey(input: PluginKeyInput): PluginKeyAction {
  // IME 组合期间和已被其他处理器消费的按键不路由。
  if (input.isComposing || input.keyCode === 229 || input.defaultPrevented) {
    return { type: "none" };
  }
  // 可编辑元素保留原生输入与光标行为。
  if (input.targetEditable) {
    return { type: "none" };
  }

  const direction = DIRECTIONS.get(input.key);
  if (direction !== undefined) {
    // 方向键即使落在按钮上也用于结果导航，而不是移动焦点。
    return { type: "navigate", direction };
  }

  // Ctrl/Meta/Alt 组合保留给系统和应用快捷键；Shift 已体现在 key 本身。
  const modified = input.ctrlKey || input.metaKey || input.altKey;

  switch (input.key) {
    case "Enter":
      // 按钮上的 Enter 交给原生激活；长按重复不重复提交；无 subinput 时无处提交。
      return input.targetInteractive || input.repeat || !input.hasSubInput
        ? { type: "none" }
        : { type: "submit" };
    case " ":
      // 按钮上的空格保留原生激活行为；无 subinput 时无处插入，组合键除外。
      return input.targetInteractive || modified || !input.hasSubInput
        ? { type: "none" }
        : { type: "text", text: " " };
    case "Backspace":
    case "Delete":
      return input.hasSubInput ? { type: "delete" } : { type: "none" };
    case "Process":
    case "Unidentified":
      // 部分输入法/平台不给出可识别 key，聚焦 subinput 以便后续输入。
      return { type: "focus" };
    default:
      break;
  }

  // Ctrl/Meta/Alt 组合保留给系统和应用快捷键；无 subinput 时字符无处写入（设计 §5.2）。
  if (modified || !input.hasSubInput) {
    return { type: "none" };
  }
  // 按码点计数：emoji 等代理对字符算作一个字符。
  if (Array.from(input.key).length === 1) {
    return { type: "text", text: input.key };
  }
  return { type: "none" };
}
