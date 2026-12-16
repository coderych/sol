import { describe, expect, it } from "vite-plus/test";
import {
  DEFAULT_SETTINGS,
  canonicalAccelerator,
  isValidHotkey,
  quickActionConflicts,
} from "../index";

describe("settings defaults and hotkeys", () => {
  it("provides valid default settings including clipboard history privacy options", () => {
    expect(DEFAULT_SETTINGS.hotkey).toBe("Shift+Space");
    expect(DEFAULT_SETTINGS.clipboardHistory.enabled).toBe(true);
    expect(DEFAULT_SETTINGS.clipboardHistory.excludedApps.length).toBeGreaterThan(0);
    expect(isValidHotkey(DEFAULT_SETTINGS.hotkey)).toBe(true);
  });

  it("validates hotkeys strictly", () => {
    expect(isValidHotkey("Ctrl+Shift+S")).toBe(true);
    expect(isValidHotkey("Command+K")).toBe(true);
    expect(isValidHotkey("CommandOrControl+P")).toBe(true);
    expect(isValidHotkey("Ctrl+Ctrl")).toBe(false);
    expect(isValidHotkey("Ctrl+Ctrl+A")).toBe(false);
    expect(isValidHotkey("Space")).toBe(false);
    expect(isValidHotkey("")).toBe(false);
  });

  it("canonicalizes modifier order and aliases consistently", () => {
    expect(canonicalAccelerator("Shift+Ctrl+S")).toBe(canonicalAccelerator("Control+Shift+s"));
    expect(canonicalAccelerator("Cmd+Alt+K")).toBe(canonicalAccelerator("Alt+Super+k"));
  });

  it("detects quick action hotkey conflicts with main hotkey and siblings", () => {
    const issues = quickActionConflicts("Ctrl+Shift+S", [
      {
        id: "qa-1",
        accelerator: "Shift+Control+S",
        kind: "settings",
        commandId: null,
        query: null,
        target: null,
        title: null,
        enabled: true,
      },
    ]);
    expect(issues.some((i) => i.field === "quickActions.0.accelerator")).toBe(true);
  });
});
