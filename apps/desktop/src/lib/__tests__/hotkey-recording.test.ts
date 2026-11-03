// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { createApp, defineComponent, nextTick, ref } from "vue";
import { useHotkeyRecording } from "../../composables/use-hotkey-recording.js";

const mocks = vi.hoisted(() => ({ pause: vi.fn() }));
vi.mock("@/lib/host", () => ({
  host: { hotkeySetRecording: mocks.pause },
  asHostError: (cause: Error) => ({ message: cause.message }),
}));
const active = ref(true);
const recorded = vi.fn();
let recorder: ReturnType<typeof useHotkeyRecording>;
let app: ReturnType<typeof createApp>;
beforeEach(() => {
  mocks.pause.mockReset().mockResolvedValue(false);
  recorded.mockClear();
  active.value = true;
  app = createApp(
    defineComponent({
      setup() {
        recorder = useHotkeyRecording(() => active.value, recorded);
        return () => null;
      },
    }),
  );
  app.mount(document.createElement("div"));
});
afterEach(async () => {
  app.unmount();
  await vi.waitFor(() => expect(recorder.recording.value).toBe(false));
  await new Promise((resolve) => setTimeout(resolve, 0));
});

it("serializes a late pause and restoration, without installing listeners after blur", async () => {
  let finish!: (value: boolean) => void;
  mocks.pause.mockImplementationOnce(
    () =>
      new Promise<boolean>((resolve) => {
        finish = resolve;
      }),
  );
  const start = recorder.start();
  await vi.waitFor(() => expect(mocks.pause).toHaveBeenCalledWith(true));
  window.dispatchEvent(new Event("blur"));
  expect(recorder.recording.value).toBe(false);
  finish(false);
  await start;
  await vi.waitFor(() => expect(mocks.pause).toHaveBeenLastCalledWith(false));
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "K", ctrlKey: true }));
  expect(recorded).not.toHaveBeenCalled();
});

it("exits and shows a pause failure instead of capturing keys", async () => {
  mocks.pause.mockRejectedValueOnce(new Error("无法暂停"));
  await recorder.start();
  expect(recorder.error.value).toBe("无法暂停");
  expect(recorder.recording.value).toBe(false);
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "K", ctrlKey: true }));
  expect(recorded).not.toHaveBeenCalled();
});

it("ignores IME events, then records and restores one complete shortcut", async () => {
  await recorder.start();
  window.dispatchEvent(
    new KeyboardEvent("keydown", { key: "K", code: "KeyK", ctrlKey: true, isComposing: true }),
  );
  window.dispatchEvent(
    new KeyboardEvent("keydown", { key: "K", code: "KeyK", ctrlKey: true, keyCode: 229 }),
  );
  expect(recorded).not.toHaveBeenCalled();
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "K", code: "KeyK", ctrlKey: true }));
  expect(recorded).toHaveBeenCalledExactlyOnceWith("Ctrl+K");
  await vi.waitFor(() => expect(mocks.pause).toHaveBeenLastCalledWith(false));
});

it("restores when leaving the active settings page", async () => {
  await recorder.start();
  active.value = false;
  await nextTick();
  await vi.waitFor(() => expect(mocks.pause).toHaveBeenLastCalledWith(false));
  expect(recorder.recording.value).toBe(false);
});
