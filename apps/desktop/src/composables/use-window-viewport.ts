import { onBeforeUnmount, onMounted } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** WebView2 在非整数 DPI 下可能多报视口像素，外壳按原生客户区布局。 */
export function useWindowViewport(): void {
  const windowHandle = getCurrentWindow();
  let unlisten: (() => void) | undefined;
  let disposed = false;
  let generation = 0;
  async function sync(): Promise<void> {
    const current = ++generation;
    const [size, scale] = await Promise.all([windowHandle.innerSize(), windowHandle.scaleFactor()]);
    if (disposed || current !== generation) return;
    const root = document.documentElement;
    root.style.width = `${size.width / scale}px`;
    root.style.height = `${size.height / scale}px`;
  }
  onMounted(async () => {
    unlisten = await windowHandle.onResized(() => void sync());
    if (disposed) unlisten();
    else await sync();
  });
  onBeforeUnmount(() => {
    disposed = true;
    unlisten?.();
  });
}
