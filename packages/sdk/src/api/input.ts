import type {
  CallOptions,
  KeyActivityEvent,
  KeyModifier,
  MouseActivityEvent,
  MouseButton,
  MouseListenerOptions,
  Point,
  Unsubscribe,
} from "@sol/core";
import { call, on } from "../core/bridge.js";
import { uiCall } from "../core/call.js";
import { requireUi } from "../core/transport.js";

export interface InputAPI {
  /** 隐藏主窗口（若为嵌入态）并向原前台应用键入文本。 */
  typeText(text: string, options?: CallOptions): Promise<void>;
  /** 模拟按下并释放按键（可带修饰键）。 */
  pressKey(key: string, modifiers?: KeyModifier[], options?: CallOptions): Promise<void>;
  /** 移动鼠标光标到指定桌面逻辑坐标。 */
  moveMouse(point: Point, options?: CallOptions): Promise<void>;
  /** 在当前位置或指定坐标模拟鼠标点击。 */
  clickMouse(
    point?: Point,
    button?: MouseButton,
    doubleClick?: boolean,
    options?: CallOptions,
  ): Promise<void>;
  /** 发起原生文件拖拽；须在指针按下事件中调用。 */
  startDrag(pathTokens: string[], options?: CallOptions): Promise<void>;
  /** 启动全局键盘活动监听（仅实时推送按键码与组合键，不记录或落盘输入内容）。 */
  startKeyListener(options?: CallOptions): Promise<void>;
  /** 停止当前会话的全局键盘活动监听。 */
  stopKeyListener(options?: CallOptions): Promise<void>;
  /** 订阅全局键盘活动事件。 */
  onKeyActivity(callback: (event: KeyActivityEvent) => void): Unsubscribe;
  /** 启动全局鼠标活动监听（默认推送点击与滚轮，可按需开启移动事件）。 */
  startMouseListener(options?: MouseListenerOptions & CallOptions): Promise<void>;
  /** 停止当前会话的全局鼠标活动监听。 */
  stopMouseListener(options?: CallOptions): Promise<void>;
  /** 订阅全局鼠标活动事件。 */
  onMouseActivity(callback: (event: MouseActivityEvent) => void): Unsubscribe;
}

export const input: InputAPI = {
  typeText: (text, options) => call("input.typeText", { text }, options),
  pressKey: (key, modifiers = [], options) => call("input.pressKey", { key, modifiers }, options),
  moveMouse: (point, options) => call("input.moveMouse", { point }, options),
  clickMouse: (point, button = "left", doubleClick = false, options) =>
    call("input.clickMouse", { point: point ?? null, button, doubleClick }, options),
  startDrag: (pathTokens, options) => uiCall("input.startDrag", { pathTokens }, options),
  startKeyListener: (options) => uiCall("input.startKeyListener", {}, options),
  stopKeyListener: (options) => uiCall("input.stopKeyListener", {}, options),
  onKeyActivity: (callback) => {
    requireUi();
    return on<KeyActivityEvent>("input-key-activity", callback);
  },
  startMouseListener: (options) =>
    uiCall("input.startMouseListener", { includeMove: options?.includeMove ?? false }, options),
  stopMouseListener: (options) => uiCall("input.stopMouseListener", {}, options),
  onMouseActivity: (callback) => {
    requireUi();
    return on<MouseActivityEvent>("input-mouse-activity", callback);
  },
};
