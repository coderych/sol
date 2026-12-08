import type {
  Unsubscribe,
  SubInputOptions,
  SubInputEvent,
  HeaderKeyEvent,
  DefaultActionEvent,
  ToastOptions,
  ConfirmOptions,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";
import { uiCall } from "../core/call.js";
import { requireUi } from "../core/transport.js";

export interface UIAPI {
  setSubInput(options: SubInputOptions | null): Promise<void>;
  /**
   * 调整当前插件窗口尺寸；嵌入页面会同步调整宿主窗口，省略的边保持当前值。
   * `height` 直接指定窗口总高度；`contentHeight` 上报插件内容区实测高度，
   * 由宿主按 Header 与边框精确换算窗口总高度，结果列表类插件优先使用它。
   */
  setWindowSize(size: { width?: number; height?: number; contentHeight?: number }): Promise<void>;
  onSubInput(callback: (event: SubInputEvent) => void): Unsubscribe;
  onHeaderKey(callback: (event: HeaderKeyEvent) => void): Unsubscribe;
  /** Header 与内容区共用的宿主默认动作；preventDefault() 只取消本次动作。 */
  onDefaultAction(callback: (event: DefaultActionEvent) => void): Unsubscribe;
  toast(options: ToastOptions): Promise<void>;
  confirm(options: ConfirmOptions): Promise<boolean>;
}

export const ui: UIAPI = {
  setSubInput: (options) => uiCall("ui.setSubInput", { options }),
  setWindowSize: (size) => uiCall("ui.setWindowSize", { ...size }),
  onSubInput: (callback) => {
    requireUi();
    return on("sub-input", callback);
  },
  onHeaderKey: (callback) => {
    requireUi();
    return on("header-key", callback);
  },
  onDefaultAction: (callback) => {
    requireUi();
    return on("default-action", callback);
  },
  toast: (options) => call("ui.toast", { options }),
  confirm: (options) => call("ui.confirm", { options }),
};
