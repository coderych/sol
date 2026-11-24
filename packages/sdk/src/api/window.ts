import type { CallOptions, PluginWindowState, Rect, Unsubscribe } from "@sol/core";
import { uiCall } from "../core/call.js";
import { on } from "../core/bridge.js";

export interface WindowAPI {
  getState(options?: CallOptions): Promise<PluginWindowState>;
  onStateChange(callback: (state: PluginWindowState) => void): Unsubscribe;
  hide(): Promise<void>;
  show(): Promise<void>;
  close(): Promise<void>;
  detach(): Promise<void>;
  minimize(): Promise<void>;
  maximize(): Promise<void>;
  unmaximize(): Promise<void>;
  setFullscreen(value: boolean): Promise<void>;
  setBounds(bounds: Rect): Promise<void>;
  setResizable(value: boolean): Promise<void>;
  setAlwaysOnTop(value: boolean): Promise<void>;
  startDragging(): Promise<void>;
  setTitle(title: string): Promise<void>;
  setHeader(options: { visible: boolean; title?: string }): Promise<void>;
  /** 会话级 Esc 开关；单次取消用 ui.onDefaultAction 的 preventDefault()，关闭按钮仍可用。 */
  setEscapeEnabled(value: boolean): Promise<void>;
}

export const window: WindowAPI = {
  getState: (options) => uiCall("window.getState", {}, options),
  onStateChange: (callback) => on<PluginWindowState>("window-state", callback),
  hide: () => uiCall("window.hide"),
  show: () => uiCall("window.show"),
  close: () => uiCall("window.close"),
  detach: () => uiCall("window.detach"),
  minimize: () => uiCall("window.minimize"),
  maximize: () => uiCall("window.maximize"),
  unmaximize: () => uiCall("window.unmaximize"),
  setFullscreen: (value) => uiCall("window.setFullscreen", { value }),
  setBounds: (bounds) => uiCall("window.setBounds", { bounds }),
  setResizable: (value) => uiCall("window.setResizable", { value }),
  setAlwaysOnTop: (value) => uiCall("window.setAlwaysOnTop", { value }),
  startDragging: () => uiCall("window.startDragging"),
  setTitle: (title) => uiCall("window.setTitle", { title }),
  setHeader: (options) => uiCall("window.setHeader", options),
  setEscapeEnabled: (value) => uiCall("window.setEscapeEnabled", { value }),
};
