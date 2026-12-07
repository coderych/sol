import type { ConfirmOptions } from "@sol/sdk";
import { reactive, watch, type Ref } from "vue";

export interface ConfirmDialogState {
  open: boolean;
  title: string;
  message: string;
  /** 需要原样展示的命令、路径等，用等宽块渲染。 */
  code: string;
  /** 触发二次确认的元素；浮层锚定在它上方，没有锚点时贴底部居中。 */
  anchor: HTMLElement | null;
  confirmLabel: string;
  destructive: boolean;
}

export const confirmState = reactive<ConfirmDialogState>({
  open: false,
  title: "",
  message: "",
  code: "",
  anchor: null,
  confirmLabel: "",
  destructive: true,
});

let resolver: ((value: boolean) => void) | null = null;

export function confirmDialog(
  options: ConfirmOptions & { whileOpen?: Ref<boolean> },
  confirmLabel = "",
  destructive = true,
  code = "",
): Promise<boolean> {
  if (options.whileOpen?.value === false) return Promise.resolve(false);
  resolver?.(false);
  confirmState.title = options.title;
  confirmState.message = options.message;
  confirmState.code = code;
  // 二次确认尽量贴在被点的按钮旁边；从命令/事件里触发时没有焦点元素，回退底部居中。
  const active = document.activeElement;
  confirmState.anchor =
    active instanceof HTMLElement && active !== document.body && active.isConnected ? active : null;
  confirmState.confirmLabel = confirmLabel;
  confirmState.destructive = destructive;
  confirmState.open = true;
  return new Promise<boolean>((resolve) => {
    const stop =
      options.whileOpen &&
      watch(
        options.whileOpen,
        (open) => {
          if (!open) settleConfirm(false);
        },
        { flush: "sync" },
      );
    resolver = (value) => {
      stop?.();
      resolve(value);
    };
  });
}

export function settleConfirm(value: boolean): void {
  const resolve = resolver;
  resolver = null;
  confirmState.open = false;
  confirmState.anchor = null;
  resolve?.(value);
}
