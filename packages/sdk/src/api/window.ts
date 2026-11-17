import type { CallOptions } from "@sol/core";
import { uiCall } from "../core/call.js";

export interface WindowAPI {
  hide(): Promise<void>;
  show(): Promise<void>;
  close(): Promise<void>;
  detach(): Promise<void>;
  setAlwaysOnTop(value: boolean): Promise<void>;
  /** 默认 Esc 返回；禁用后由插件自行处理，关闭按钮仍可用。 */
  setEscapeEnabled(value: boolean): Promise<void>;
  pinImage(assetId: string, options?: CallOptions): Promise<{ sessionId: string }>;
}

export const window: WindowAPI = {
  hide: () => uiCall("window.hide"),
  show: () => uiCall("window.show"),
  close: () => uiCall("window.close"),
  detach: () => uiCall("window.detach"),
  setAlwaysOnTop: (value) => uiCall("window.setAlwaysOnTop", { value }),
  setEscapeEnabled: (value) => uiCall("window.setEscapeEnabled", { value }),
  pinImage: (assetId, options) => uiCall("window.pinImage", { assetId }, options),
};
