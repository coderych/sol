import type {
  CallOptions,
  JsonValue,
  PluginContextMenuEvent,
  PluginWindowState,
  Rect,
  Unsubscribe,
} from "@sol/core";
import { uiCall } from "../core/call.js";
import { on } from "../core/bridge.js";
import { requireUi } from "../core/transport.js";

export type WindowResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

export interface WindowAPI {
  /** 为当前 UI 指令新建独立窗口，不改变常规调用的实例复用行为。 */
  create(params?: { args?: JsonValue }, options?: CallOptions): Promise<void>;
  getState(options?: CallOptions): Promise<PluginWindowState>;
  onStateChange(callback: (state: PluginWindowState) => void): Unsubscribe;
  onContextMenu(callback: (event: PluginContextMenuEvent) => void): Unsubscribe;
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
  setSkipTaskbar(value: boolean): Promise<void>;
  setAlwaysOnTop(value: boolean): Promise<void>;
  setTransparent(value: boolean): Promise<void>;
  setIgnoreCursorEvents(
    value: boolean,
    options?: { forward?: boolean; interactiveRects?: Rect[] },
  ): Promise<void>;
  startDragging(): Promise<void>;
  startResize(direction: WindowResizeDirection): Promise<void>;
  setTitle(title: string): Promise<void>;
  setHeader(options: { visible: boolean; title?: string }): Promise<void>;
  /** 会话级 Esc 开关；单次取消用 ui.onDefaultAction 的 preventDefault()，关闭按钮仍可用。 */
  setEscapeEnabled(value: boolean): Promise<void>;
}

export const window: WindowAPI = {
  create: (params = {}, options) => uiCall("window.create", params, options),
  getState: (options) => uiCall("window.getState", {}, options),
  onStateChange: (callback) => {
    requireUi();
    return on<PluginWindowState>("window-state", callback);
  },
  onContextMenu: (callback) => {
    requireUi();
    return on<PluginContextMenuEvent>("context-menu", callback);
  },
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
  setSkipTaskbar: (value) => uiCall("window.setSkipTaskbar", { value }),
  setAlwaysOnTop: (value) => uiCall("window.setAlwaysOnTop", { value }),
  setTransparent: (value) => uiCall("window.setTransparent", { value }),
  setIgnoreCursorEvents: (value, options) =>
    uiCall("window.setIgnoreCursorEvents", {
      value,
      forward: options?.forward ?? false,
      ...(options?.interactiveRects ? { interactiveRects: options.interactiveRects } : {}),
    }),
  startDragging: () => uiCall("window.startDragging"),
  startResize: (direction) => uiCall("window.startResize", { direction }),
  setTitle: (title) => uiCall("window.setTitle", { title }),
  setHeader: (options) => uiCall("window.setHeader", options),
  setEscapeEnabled: (value) => uiCall("window.setEscapeEnabled", { value }),
};
