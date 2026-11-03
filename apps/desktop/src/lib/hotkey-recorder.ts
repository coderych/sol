export interface HotkeyRecordEvent {
  key: string;
  code?: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "OS"]);

export function formatModifiers(event: HotkeyRecordEvent): string {
  const parts: string[] = [];
  if (event.ctrlKey) {
    parts.push("Ctrl");
  }
  if (event.altKey) {
    parts.push("Alt");
  }
  if (event.shiftKey) {
    parts.push("Shift");
  }
  if (event.metaKey) {
    parts.push("Super");
  }
  return parts.join("+");
}

function normalizeKey(key: string, code?: string): string | null {
  // macOS Option 会把字母转换成特殊字符，录制时使用物理键码。
  if (code && /^(Key[A-Z]|Digit[0-9])$/.test(code)) {
    return code.replace(/^(Key|Digit)/, "");
  }
  if (key === " " || key === "Spacebar") {
    return "Space";
  }
  if (key === "+") {
    return "Plus";
  }
  if (key === "-") {
    return "Minus";
  }
  if (key === "Plus" || key === "Minus") {
    return key;
  }
  if (key.length === 1) {
    return key.toUpperCase();
  }
  if (/^F\d{1,2}$/i.test(key)) {
    return key.toUpperCase();
  }
  const named = [
    "Enter",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
  ];
  return named.includes(key) ? key : null;
}

/** 录制过程中的实时显示；只有修饰键时返回修饰键串。 */
export function previewHotkey(event: HotkeyRecordEvent): string {
  const modifiers = formatModifiers(event);
  if (MODIFIER_KEYS.has(event.key)) {
    return modifiers;
  }
  const key = normalizeKey(event.key, event.code);
  if (!key) {
    return modifiers;
  }
  return modifiers ? `${modifiers}+${key}` : key;
}

/** 完整组合键；未包含修饰键或不可识别时返回 null。 */
export function acceleratorFromEvent(event: HotkeyRecordEvent): string | null {
  if (MODIFIER_KEYS.has(event.key)) {
    return null;
  }
  const modifiers = formatModifiers(event);
  const key = normalizeKey(event.key, event.code);
  if (!key || !modifiers) {
    return null;
  }
  return `${modifiers}+${key}`;
}
