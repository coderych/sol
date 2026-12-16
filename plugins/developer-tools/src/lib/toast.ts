import { sol, type ToastTone } from "@sol/sdk";

export type { ToastTone };

export function showToast(
  message: string,
  tone: ToastTone = "info",
  duration = tone === "error" ? 5500 : 3500,
): void {
  const text = message.trim();
  if (!text) return;
  void sol.ui.toast({ message: text, tone, duration }).catch(() => {});
}
