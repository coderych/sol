import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { asHostError, host } from "@/lib/host";
import { acceleratorFromEvent, previewHotkey } from "@/lib/hotkey-recorder";

// 两个录制入口共用宿主暂停态，按请求顺序完成，避免迟到的暂停覆盖恢复。
let pending: Promise<unknown> = Promise.resolve();
function setRecording(active: boolean): Promise<boolean> {
  const request = pending.then(() => host.hotkeySetRecording(active));
  pending = request.catch(() => undefined);
  return request;
}

export function useHotkeyRecording(
  active: () => boolean,
  onRecorded: (accelerator: string) => void,
) {
  const recording = ref(false);
  const preview = ref("");
  const error = ref<string | null>(null);
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function stop(): void {
    if (!recording.value) return;
    generation++;
    recording.value = false;
    preview.value = "";
    clearTimeout(timer);
    window.removeEventListener("keydown", onKeydown, true);
    window.removeEventListener("keyup", onKeyup, true);
    void setRecording(false).catch((cause) => (error.value = asHostError(cause).message));
  }

  function onKeydown(event: KeyboardEvent): void {
    if (!recording.value || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.key === "Escape") {
      stop();
      return;
    }
    preview.value = previewHotkey(event);
    const accelerator = acceleratorFromEvent(event);
    if (accelerator) {
      stop();
      onRecorded(accelerator);
    }
  }

  function onKeyup(event: KeyboardEvent): void {
    if (!recording.value || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    preview.value = previewHotkey(event);
  }

  async function start(): Promise<void> {
    if (recording.value || !active()) return;
    const request = ++generation;
    recording.value = true;
    error.value = null;
    preview.value = "";
    try {
      await setRecording(true);
    } catch (cause) {
      if (request === generation) {
        error.value = asHostError(cause).message;
        stop();
      }
      return;
    }
    if (request !== generation) return;
    if (!active()) {
      stop();
      return;
    }
    window.addEventListener("keydown", onKeydown, true);
    window.addEventListener("keyup", onKeyup, true);
    // 先结束 WebView 捕获，再由宿主的 30 秒兜底恢复全局快捷键。
    timer = setTimeout(stop, 29_000);
  }

  onMounted(() => window.addEventListener("blur", stop));
  watch(active, (value) => {
    if (!value) stop();
  });
  onBeforeUnmount(() => {
    window.removeEventListener("blur", stop);
    stop();
  });
  return { recording, preview, error, start, stop };
}
