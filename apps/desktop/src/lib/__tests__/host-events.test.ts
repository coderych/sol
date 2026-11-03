import { expect, it, vi } from "vite-plus/test";
import { listenHost } from "../host.js";

const mocks = vi.hoisted(() => ({ local: vi.fn(), global: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ listen: mocks.local }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.global }));

it("subscribes host events to the current window instead of all windows", async () => {
  const handler = vi.fn();
  const unlisten = vi.fn();
  mocks.local.mockResolvedValue(unlisten);
  expect(await listenHost("window:shown", handler)).toBe(unlisten);
  expect(mocks.global).not.toHaveBeenCalled();
  expect(mocks.local).toHaveBeenCalledWith("window:shown", expect.any(Function));
  mocks.local.mock.calls[0]![1]({ payload: "current-window" });
  expect(handler).toHaveBeenCalledWith("current-window");
});
