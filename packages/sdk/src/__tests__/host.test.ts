import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vite-plus/test";
import { sol, SolError } from "../index.js";
import type { Transport, BridgeRequest } from "../core/transport.js";

let events: ((event: { type: string; payload: unknown }) => void)[];
let invoke: Mock<Transport["invoke"]>;
let subscribed: boolean;

beforeEach(() => {
  events = [];
  subscribed = false;
  invoke = vi.fn<Transport["invoke"]>((request: BridgeRequest) => ({
    requestId: request.requestId,
    ok: true,
    result: {
      sdkVersion: "0.1.0",
      hostVersion: "1.4.0",
      platform: "windows",
      locale: "en-US",
      presentation: "embedded",
      theme: { appearance: "dark", reducedMotion: false, fontScale: 1 },
    },
  }));
  const transport: Transport = {
    kind: "ui",
    invoke,
    subscribe: (callback) => {
      subscribed = true;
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

describe("host info and locale events", () => {
  it("reports the bridge SDK version without a legacy apiVersion", async () => {
    const info = await sol.host.getInfo();
    expect(subscribed).toBe(false);
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ method: "host.getInfo", params: {} }),
    );
    expect(info.sdkVersion).toBe("0.1.0");
    expect(info.locale).toBe("en-US");
    expect("apiVersion" in info).toBe(false);
  });

  it("delivers locale events to every subscriber until each unsubscribes", () => {
    const first = vi.fn();
    const second = vi.fn();
    const offFirst = sol.host.onLocaleChange(first);
    const offSecond = sol.host.onLocaleChange(second);
    const emit = (type: string, payload: unknown) => {
      for (const event of events) event({ type, payload });
    };
    emit("locale", "en-US");
    emit("theme", { appearance: "light" });
    expect(first.mock.calls).toEqual([["en-US"]]);
    expect(second.mock.calls).toEqual([["en-US"]]);
    offFirst();
    offFirst();
    emit("locale", "zh-CN");
    expect(first.mock.calls).toEqual([["en-US"]]);
    expect(second.mock.calls).toEqual([["en-US"], ["zh-CN"]]);
    offSecond();
    expect(events).toHaveLength(0);
  });

  it("rejects onLocaleChange outside UI sessions", () => {
    vi.stubGlobal("__SOL_TRANSPORT__", {
      kind: "script",
      invoke,
      subscribe: () => () => {},
    });
    let error: unknown;
    try {
      sol.host.onLocaleChange(() => {});
    } catch (caught) {
      error = caught;
    }
    expect(error).toBeInstanceOf(SolError);
    expect(error).toMatchObject({ code: "INVALID_CONTEXT" });
    expect(invoke).not.toHaveBeenCalled();
  });
});
