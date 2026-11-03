// @vitest-environment happy-dom
import { runInNewContext } from "node:vm";
import { expect, it, vi } from "vite-plus/test";
import keyboard from "../../../src-tauri/src/plugins/host-keyboard.js?raw";

it("handles Esc inside the isolated plugin without the SDK or plugin cooperation", async () => {
  const invoke = vi.fn().mockResolvedValue({ ok: true });
  let handler!: (event: KeyboardEvent) => void;
  const addEventListener = vi.fn((_type, callback) => {
    if (_type === "keydown") handler = callback;
  });
  runInNewContext(keyboard, {
    window: { addEventListener, __TAURI_INTERNALS__: { invoke } },
  });
  expect(addEventListener).toHaveBeenCalledWith("keydown", expect.any(Function), true);
  handler(new KeyboardEvent("keydown", { key: "Escape", isComposing: true }));
  handler(new KeyboardEvent("keydown", { key: "Enter" }));
  expect(invoke).not.toHaveBeenCalled();
  const escape = new KeyboardEvent("keydown", { key: "Escape", cancelable: true });
  handler(escape);
  expect(escape.defaultPrevented).toBe(true);
  expect(invoke).toHaveBeenCalledWith("plugin_bridge", {
    request: expect.objectContaining({ method: "window.close" }),
  });
});
