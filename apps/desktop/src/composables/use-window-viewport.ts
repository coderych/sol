import { onBeforeUnmount, onMounted } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** 外壳同时受原生客户区和 WebView 可见区域约束，兼容 DPI 与页面缩放。 */
export function useWindowViewport(): void {
  const windowHandle = getCurrentWindow();
  let unlisten: (() => void) | undefined;
  let disposed = false;
  let generation = 0;
  let rafId: number | null = null;
  const timers = new Set<ReturnType<typeof setTimeout>>();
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
    const root = document.documentElement;
    root.style.width = `${Math.min(size.width / scale, window.innerWidth)}px`;
    root.style.height = `${Math.min(size.height / scale, window.innerHeight)}px`;
  }
  // 原生改尺寸后 WebView 视口可能晚一拍更新，innerWidth 上限会把外壳锁在旧尺寸；
  // 因此 resize 后补几次同步，等视口追上再收敛。
  function schedule(delay: number): void {
    const timer = setTimeout(() => {
      timers.delete(timer);
      void sync();
    }, delay);
    timers.add(timer);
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
    for (const timer of timers) clearTimeout(timer);
    timers.clear();
    window.removeEventListener("resize", onResize);
    unlisten?.();
  });
}
