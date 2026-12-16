import { ref } from "vue";

export type ToastTone = "success" | "warning" | "error" | "info";

export interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

const items = ref<ToastItem[]>([]);
const timers = new Map<number, ReturnType<typeof setTimeout>>();
let nextId = 1;

export function dismissToast(id: number): void {
  const timer = timers.get(id);
  if (timer) {
    clearTimeout(timer);
    timers.delete(id);
  }
  items.value = items.value.filter((item) => item.id !== id);
}

export function showToast(message: string, tone: ToastTone = "success", duration = 5000): number {
  const id = nextId++;
  const oldest = items.value[0];
  if (items.value.length >= 4 && oldest) {
    dismissToast(oldest.id);
  }
  items.value.push({ id, message, tone });
  if (duration > 0) {
    timers.set(
      id,
      setTimeout(() => dismissToast(id), duration),
    );
  }
  return id;
}

export function useToasts() {
  return { items, dismissToast };
}
