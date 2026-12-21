import { onBeforeUnmount, onMounted } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** 外壳仅在 WebView 视口大于原生客户区时夹紧尺寸；正常情况下保持 100% 以零延迟跟随视口缩放。 */
export function useWindowViewport(): void {
  const windowHandle = getCurrentWindow();
  let unlisten: (() => void) | undefined;
  let disposed = false;
  let generation = 0;
  let rafId: number | null = null;
  const timers = new Map<number, ReturnType<typeof setTimeout>>();
  async function sync(): Promise<void> {
    const current = ++generation;
    let size: { width: number; height: number };
    try {
      size = await windowHandle.innerSize();
    } catch {
      return;
    }
    if (disposed || current !== generation) return;
    const scale = window.devicePixelRatio || 1;
    const nativeW = size.width / scale;
    const nativeH = size.height / scale;
    const root = document.documentElement;
    // 只在视口超出物理客户区（缩放/分数 DPI 偏差）时写死像素上限；
    // 其余情况保持 100%，避免原生改尺寸期间把根元素锁在旧的 window.innerHeight 上造成展开延迟。
    root.style.width = window.innerWidth > nativeW ? `${nativeW}px` : "100%";
    root.style.height = window.innerHeight > nativeH ? `${nativeH}px` : "100%";
  }
  function schedule(delay: number): void {
    const previous = timers.get(delay);
    if (previous !== undefined) clearTimeout(previous);
    const timer = setTimeout(() => {
      timers.delete(delay);
      void sync();
    }, delay);
    timers.set(delay, timer);
  }
  const onResize = () => {
    void sync();
    if (rafId !== null) cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(() => {
      rafId = null;
      void sync();
    });
    schedule(120);
    schedule(400);
  };
  onMounted(async () => {
    window.addEventListener("resize", onResize);
    unlisten = await windowHandle.onResized(onResize);
    if (disposed) unlisten();
    else await sync();
  });
  onBeforeUnmount(() => {
    disposed = true;
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
    for (const timer of timers.values()) clearTimeout(timer);
    timers.clear();
    window.removeEventListener("resize", onResize);
    unlisten?.();
  });
}
