import { describe, expect, it } from "vite-plus/test";
import { resolvePluginKey, type PluginKeyInput } from "../plugin-keyboard.js";

function key(partial: Partial<PluginKeyInput> = {}): PluginKeyInput {
  return {
    key: "",
    keyCode: 0,
    isComposing: false,
    defaultPrevented: false,
    repeat: false,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    targetEditable: false,
    targetInteractive: false,
    hasSubInput: true,
    ...partial,
  };
}

describe("resolvePluginKey", () => {
  it("routes arrows to navigate, even over interactive targets", () => {
    expect(resolvePluginKey(key({ key: "ArrowUp" }))).toEqual({
      type: "navigate",
      direction: "up",
    });
    expect(resolvePluginKey(key({ key: "ArrowDown" }))).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(resolvePluginKey(key({ key: "ArrowLeft" }))).toEqual({
      type: "navigate",
      direction: "left",
    });
    expect(resolvePluginKey(key({ key: "ArrowRight" }))).toEqual({
      type: "navigate",
      direction: "right",
    });
    expect(resolvePluginKey(key({ key: "ArrowDown", targetInteractive: true }))).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(resolvePluginKey(key({ key: "ArrowDown", shiftKey: true }))).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(resolvePluginKey(key({ key: "ArrowDown", ctrlKey: true }))).toEqual({
      type: "navigate",
      direction: "down",
    });
  });

  it("routes printable keys to text", () => {
    expect(resolvePluginKey(key({ key: "a" }))).toEqual({ type: "text", text: "a" });
    expect(resolvePluginKey(key({ key: "1" }))).toEqual({ type: "text", text: "1" });
    expect(resolvePluginKey(key({ key: "你" }))).toEqual({ type: "text", text: "你" });
    expect(resolvePluginKey(key({ key: "😀" }))).toEqual({ type: "text", text: "😀" });
    expect(resolvePluginKey(key({ key: "a", targetInteractive: true }))).toEqual({
      type: "text",
      text: "a",
    });
  });

  it("submits Enter only when the target is not interactive and a subinput exists", () => {
    expect(resolvePluginKey(key({ key: "Enter" }))).toEqual({ type: "submit" });
    expect(resolvePluginKey(key({ key: "Enter", targetInteractive: true }))).toEqual({
      type: "none",
    });
    expect(resolvePluginKey(key({ key: "Enter", hasSubInput: false }))).toEqual({ type: "none" });
  });

  it("keeps Space on interactive targets and routes it as text elsewhere", () => {
    expect(resolvePluginKey(key({ key: " ", targetInteractive: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " " }))).toEqual({ type: "text", text: " " });
  });

  it("deletes on Backspace/Delete only when a subinput exists", () => {
    expect(resolvePluginKey(key({ key: "Backspace" }))).toEqual({ type: "delete" });
    expect(resolvePluginKey(key({ key: "Delete" }))).toEqual({ type: "delete" });
    expect(resolvePluginKey(key({ key: "Backspace", hasSubInput: false }))).toEqual({
      type: "none",
    });
    expect(resolvePluginKey(key({ key: "Delete", hasSubInput: false }))).toEqual({ type: "none" });
  });

  it("does not route keys from editable targets", () => {
    expect(resolvePluginKey(key({ key: "ArrowDown", targetEditable: true }))).toEqual({
      type: "none",
    });
    expect(resolvePluginKey(key({ key: "a", targetEditable: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Enter", targetEditable: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Backspace", targetEditable: true }))).toEqual({
      type: "none",
    });
    expect(resolvePluginKey(key({ key: " ", targetEditable: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Process", targetEditable: true }))).toEqual({
      type: "none",
    });
  });

  it("ignores IME composition and the 229 keyCode", () => {
    expect(resolvePluginKey(key({ key: "a", isComposing: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Enter", isComposing: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "a", keyCode: 229 }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Enter", keyCode: 229 }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " ", keyCode: 229 }))).toEqual({ type: "none" });
  });

  it("ignores defaultPrevented events", () => {
    expect(resolvePluginKey(key({ key: "a", defaultPrevented: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "Enter", defaultPrevented: true }))).toEqual({
      type: "none",
    });
    expect(resolvePluginKey(key({ key: "ArrowDown", defaultPrevented: true }))).toEqual({
      type: "none",
    });
  });

  it("ignores characters combined with Ctrl/Meta/Alt but keeps Shift characters", () => {
    expect(resolvePluginKey(key({ key: "a", ctrlKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "a", metaKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "a", altKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " ", ctrlKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " ", metaKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " ", altKey: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "A", shiftKey: true }))).toEqual({
      type: "text",
      text: "A",
    });
    expect(resolvePluginKey(key({ key: "!", shiftKey: true }))).toEqual({
      type: "text",
      text: "!",
    });
    expect(resolvePluginKey(key({ key: " ", shiftKey: true }))).toEqual({
      type: "text",
      text: " ",
    });
  });

  it("focuses the subinput for Process/Unidentified", () => {
    expect(resolvePluginKey(key({ key: "Process" }))).toEqual({ type: "focus" });
    expect(resolvePluginKey(key({ key: "Unidentified" }))).toEqual({ type: "focus" });
  });

  it("navigates without a subinput but does not route characters or Space", () => {
    expect(resolvePluginKey(key({ key: "ArrowDown", hasSubInput: false }))).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(resolvePluginKey(key({ key: "a", hasSubInput: false }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: " ", hasSubInput: false }))).toEqual({ type: "none" });
  });

  it("ignores prototype-chain keys instead of resolving a bogus direction", () => {
    for (const pressed of ["constructor", "__proto__", "toString", "hasOwnProperty"]) {
      expect(resolvePluginKey(key({ key: pressed }))).toEqual({ type: "none" });
    }
  });

  it("does not resubmit on key repeat but allows repeated navigation and deletion", () => {
    expect(resolvePluginKey(key({ key: "Enter", repeat: true }))).toEqual({ type: "none" });
    expect(resolvePluginKey(key({ key: "ArrowDown", repeat: true }))).toEqual({
      type: "navigate",
      direction: "down",
    });
    expect(resolvePluginKey(key({ key: "Backspace", repeat: true }))).toEqual({ type: "delete" });
    expect(resolvePluginKey(key({ key: "a", repeat: true }))).toEqual({ type: "text", text: "a" });
  });

  it("ignores named and control keys", () => {
    for (const pressed of ["Escape", "Tab", "F5", "Dead", "Shift", "CapsLock", ""]) {
      expect(resolvePluginKey(key({ key: pressed }))).toEqual({ type: "none" });
    }
  });
});
