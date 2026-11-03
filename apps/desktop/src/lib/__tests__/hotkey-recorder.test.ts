import { describe, expect, it } from "vite-plus/test";
import {
  acceleratorFromEvent,
  formatModifiers,
  previewHotkey,
  type HotkeyRecordEvent,
} from "../hotkey-recorder.js";

function key(partial: Partial<HotkeyRecordEvent>): HotkeyRecordEvent {
  return {
    key: "",
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    ...partial,
  };
}

describe("hotkey-recorder", () => {
  it("组合键按固定顺序格式化", () => {
    expect(formatModifiers(key({ altKey: true, ctrlKey: true }))).toBe("Ctrl+Alt");
  });

  it("实时预览修饰键与主键", () => {
    expect(previewHotkey(key({ key: "Control", ctrlKey: true }))).toBe("Ctrl");
    expect(previewHotkey(key({ key: "K", ctrlKey: true, shiftKey: true }))).toBe("Ctrl+Shift+K");
    expect(previewHotkey(key({ key: " ", altKey: true }))).toBe("Alt+Space");
  });

  it("只有带修饰键的组合才提交", () => {
    expect(acceleratorFromEvent(key({ key: "K", ctrlKey: true }))).toBe("Ctrl+K");
    expect(acceleratorFromEvent(key({ key: "F2", altKey: true }))).toBe("Alt+F2");
    expect(acceleratorFromEvent(key({ key: "K" }))).toBeNull();
    expect(acceleratorFromEvent(key({ key: "Control", ctrlKey: true }))).toBeNull();
  });

  it("macOS Command 和 Option 组合可录制为原生加速键", () => {
    expect(acceleratorFromEvent(key({ key: "k", metaKey: true }))).toBe("Super+K");
    expect(acceleratorFromEvent(key({ key: " ", altKey: true }))).toBe("Alt+Space");
    expect(acceleratorFromEvent(key({ key: "˚", code: "KeyK", altKey: true }))).toBe("Alt+K");
    expect(previewHotkey(key({ key: "¡", code: "Digit1", altKey: true }))).toBe("Alt+1");
  });
});
