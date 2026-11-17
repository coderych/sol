import type {
  Unsubscribe,
  SubInputOptions,
  SubInputEvent,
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
  toast(options: ToastOptions): Promise<void>;
  confirm(options: ConfirmOptions): Promise<boolean>;
}

export const ui: UIAPI = {
  setSubInput: (options) => uiCall("ui.setSubInput", { options }),
  onSubInput: (callback) => {
    requireUi();
    return on("sub-input", callback);
  },
  toast: (options) => call("ui.toast", { options }),
  confirm: (options) => call("ui.confirm", { options }),
};
