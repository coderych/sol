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
  onSubInput(callback: (event: SubInputEvent) => void): Unsubscribe;
  onHeaderKey(callback: (event: HeaderKeyEvent) => void): Unsubscribe;
  /** Header 与内容区共用的宿主默认动作；preventDefault() 只取消本次动作。 */
  onDefaultAction(callback: (event: DefaultActionEvent) => void): Unsubscribe;
  toast(options: ToastOptions): Promise<void>;
  confirm(options: ConfirmOptions): Promise<boolean>;
}

export const ui: UIAPI = {
  setSubInput: (options) => uiCall("ui.setSubInput", { options }),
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
