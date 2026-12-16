import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vite-plus/test";
import { sol } from "../index.js";
import type { BridgeRequest, Transport } from "../core/transport.js";

let events: ((event: { type: string; payload: unknown }) => void)[];
let invoke: Mock<Transport["invoke"]>;

beforeEach(() => {
  events = [];
  invoke = vi.fn<Transport["invoke"]>((request: BridgeRequest) => ({
    requestId: request.requestId,
    ok: true,
    result: null,
  }));
  const transport: Transport = {
    kind: "ui",
    invoke,
    subscribe: (callback) => {
      events.push(callback);
      return () => {
        events = events.filter((handler) => handler !== callback);
      };
    },
  };
  vi.stubGlobal("__SOL_TRANSPORT__", transport);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("extended SDK APIs", () => {
  it("routes screen, display, and recording calls through the bridge", async () => {
    await sol.screen.getDisplays();
    await sol.screen.getCursorPoint();
    await sol.screen.screenToDipPoint({ x: 200, y: 100 });
    await sol.screen.record.getCurrent();

    expect(invoke).toHaveBeenCalledWith(expect.objectContaining({ method: "screen.getDisplays" }));
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "screen.getCursorPoint" }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "screen.screenToDipPoint",
        params: { point: { x: 200, y: 100 } },
      }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "screen.record.getCurrent" }),
    );
  });

  it("routes window transparency and cursor pass-through", async () => {
    await sol.window.setTransparent(true);
    await sol.window.setIgnoreCursorEvents(true, { forward: true });

    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "window.setTransparent", params: { value: true } }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "window.setIgnoreCursorEvents",
        params: { value: true, forward: true },
      }),
    );
  });

  it("delivers custom context-menu events", () => {
    const callback = vi.fn();
    const off = sol.window.onContextMenu(callback);
    for (const handler of events) {
      handler({ type: "context-menu", payload: { id: "open-project", event: "click" } });
    }
    expect(callback).toHaveBeenCalledWith({ id: "open-project", event: "click" });
    off();
  });

  it("routes input simulation and drag calls", async () => {
    await sol.input.typeText("hello", { invocationId: "inv-1" });
    await sol.input.pressKey("Enter", ["ctrl"], { invocationId: "inv-1" });
    await sol.input.moveMouse({ x: 100, y: 200 }, { invocationId: "inv-1" });
    await sol.input.clickMouse({ x: 100, y: 200 }, "right", true, { invocationId: "inv-1" });
    await sol.input.startDrag(["token-1"], { invocationId: "inv-1" });

    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "input.typeText", params: { text: "hello" } }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "input.pressKey",
        params: { key: "Enter", modifiers: ["ctrl"] },
      }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "input.clickMouse",
        params: { point: { x: 100, y: 200 }, button: "right", doubleClick: true },
      }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "input.startDrag", params: { pathTokens: ["token-1"] } }),
    );
  });

  it("routes input key and mouse listener calls and delivers events", async () => {
    const keyCb = vi.fn();
    const mouseCb = vi.fn();
    const offKey = sol.input.onKeyActivity(keyCb);
    const offMouse = sol.input.onMouseActivity(mouseCb);

    await sol.input.startKeyListener({ invocationId: "inv-1" });
    await sol.input.stopKeyListener({ invocationId: "inv-1" });
    await sol.input.startMouseListener({ includeMove: true, invocationId: "inv-1" });
    await sol.input.stopMouseListener({ invocationId: "inv-1" });

    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "input.startKeyListener" }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "input.stopKeyListener" }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "input.startMouseListener",
        params: { includeMove: true },
      }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "input.stopMouseListener" }),
    );

    for (const handler of events) {
      handler({
        type: "input-key-activity",
        payload: { key: "A", vk: 65, modifiers: [], timestamp: 100 },
      });
      handler({
        type: "input-mouse-activity",
        payload: { kind: "down", button: "left", x: 10, y: 20, timestamp: 101 },
      });
    }
    expect(keyCb).toHaveBeenCalledWith({ key: "A", vk: 65, modifiers: [], timestamp: 100 });
    expect(mouseCb).toHaveBeenCalledWith({
      kind: "down",
      button: "left",
      x: 10,
      y: 20,
      timestamp: 101,
    });
    offKey();
    offMouse();
  });

  it("routes schedule requests and delivers trigger events", async () => {
    const trigger = vi.fn();
    const off = sol.schedule.onTrigger(trigger);

    await sol.schedule.request(
      { code: "daily", label: "Daily Sync", trigger: { kind: "cron", cron: "0 9 * * *" } },
      { invocationId: "inv-1" },
    );
    await sol.schedule.list();
    await sol.schedule.remove("daily", { invocationId: "inv-1" });

    for (const handler of events) {
      handler({ type: "schedule-trigger", payload: { code: "daily", triggeredAt: 12345 } });
    }
    expect(trigger).toHaveBeenCalledWith({ code: "daily", triggeredAt: 12345 });
    off();
  });

  it("handles search.onProvide query and select round-trips", async () => {
    const off = sol.search.onProvide(
      (ctx) => [{ id: "item-1", title: `Result for ${ctx.query}` }],
      (ctx) => ctx.suggestion.id === "item-1",
    );

    for (const handler of events) {
      handler({
        type: "search-query",
        payload: { queryId: "q-1", commandId: "cmd", commandCode: "c", query: "sol" },
      });
    }
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        expect.objectContaining({
          method: "search.respond",
          params: {
            queryId: "q-1",
            suggestions: [{ id: "item-1", title: "Result for sol" }],
          },
        }),
      );
    });

    for (const handler of events) {
      handler({
        type: "search-select",
        payload: {
          selectId: "s-1",
          commandId: "cmd",
          commandCode: "c",
          query: "sol",
          suggestion: { id: "item-1", title: "Result for sol" },
        },
      });
    }
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        expect.objectContaining({
          method: "search.selectResult",
          params: { selectId: "s-1", enter: true },
        }),
      );
    });
    off();
  });

  it("routes dynamic commands, dispatch, shortcuts, files, and system context", async () => {
    await sol.commands.upsertDynamic({ code: "bm-1", name: "Bookmark 1" }, { invocationId: "i" });
    await sol.commands.listDynamic(["bm-1"]);
    await sol.commands.removeDynamic("bm-1", { invocationId: "i" });
    await sol.commands.dispatch({ keyword: "translate" }, { query: "hi" }, { invocationId: "i" });
    await sol.commands.getShortcut("com.demo:open");
    await sol.commands.openShortcutSettings("com.demo:open", { invocationId: "i" });
    await sol.files.selectSave({ suggestedName: "out.txt" }, { invocationId: "i" });
    await sol.files.open("tok-1", { invocationId: "i" });
    await sol.files.trash("tok-1", "a.txt", { invocationId: "i" });
    await sol.system.getPath("downloads");
    await sol.system.beep({ invocationId: "i" });
    await sol.system.getActiveWindow({ invocationId: "i" });
    await sol.system.getCurrentFolderPath({ invocationId: "i" });
    await sol.system.getCurrentBrowserUrl({ invocationId: "i" });

    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "commands.upsertDynamic" }),
    );
    expect(invoke).toHaveBeenCalledWith(expect.objectContaining({ method: "commands.dispatch" }));
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "commands.getShortcut" }),
    );
    expect(invoke).toHaveBeenCalledWith(expect.objectContaining({ method: "files.selectSave" }));
    expect(invoke).toHaveBeenCalledWith(expect.objectContaining({ method: "system.getPath" }));
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "system.getActiveWindow" }),
    );
  });

  it("forwards confirmed flag on process.exec and routes screen.pickColor", async () => {
    await sol.process.exec(
      { token: "dir-1", command: "rm -rf temp", cwd: "sub", timeoutMs: 5000, confirmed: true },
      { invocationId: "i" },
    );
    await sol.screen.pickColor("asset-1", { x: 12, y: 34 }, { invocationId: "i" });

    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "process.exec",
        params: {
          token: "dir-1",
          command: "rm -rf temp",
          cwd: "sub",
          timeoutMs: 5000,
          confirmed: true,
        },
      }),
    );
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        method: "screen.pickColor",
        params: { assetId: "asset-1", point: { x: 12, y: 34 } },
      }),
    );
  });
});
