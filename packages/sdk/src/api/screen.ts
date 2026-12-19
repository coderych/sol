import type {
  Annotation,
  AudioDevice,
  AudioTrackOptions,
  CallOptions,
  CaptureOptions,
  CaptureSelection,
  CaptureSelectionRequest,
  CaptureSource,
  Color,
  DisplayInfo,
  ImageInput,
  Point,
  RecordingOptions,
  RecordingResult,
  RecordingSnapshot,
  Rect,
  ScrollCaptureOptions,
  ScrollCaptureState,
} from "@sol/core";
import { call, callBinary } from "../core/bridge.js";
import { uiCall } from "../core/call.js";

export interface RecordingHistoryItem {
  taskId: string;
  assetId: string;
  format: "mp4" | "gif";
  byteSize: number;
  elapsedMs: number;
  width?: number;
  height?: number;
  createdAt?: number;
}

export interface ScreenAPI {
  sources(options?: CallOptions): Promise<CaptureSource[]>;
  createSelection(
    request: CaptureSelectionRequest,
    options?: CallOptions,
  ): Promise<CaptureSelection>;
  capture(captureOptions: CaptureOptions, options?: CallOptions): Promise<ImageInput>;
  /** 从已有图像资产的指定像素坐标取色。 */
  pickColor(assetId: string, point: Point, options?: CallOptions): Promise<Color>;
  getDisplays(options?: CallOptions): Promise<DisplayInfo[]>;
  getPrimaryDisplay(options?: CallOptions): Promise<DisplayInfo>;
  getCursorPoint(options?: CallOptions): Promise<Point>;
  getDisplayNearestPoint(point: Point, options?: CallOptions): Promise<DisplayInfo>;
  getDisplayMatching(rect: Rect, options?: CallOptions): Promise<DisplayInfo>;
  screenToDipPoint(point: Point, options?: CallOptions): Promise<Point>;
  dipToScreenPoint(point: Point, options?: CallOptions): Promise<Point>;
  screenToDipRect(rect: Rect, options?: CallOptions): Promise<Rect>;
  dipToScreenRect(rect: Rect, options?: CallOptions): Promise<Rect>;
  scroll: {
    start(scrollOptions: ScrollCaptureOptions, options?: CallOptions): Promise<ScrollCaptureState>;
    get(taskId: string, options?: CallOptions): Promise<ScrollCaptureState>;
    finish(taskId: string, options?: CallOptions): Promise<ImageInput>;
    cancel(taskId: string, options?: CallOptions): Promise<void>;
  };
  record: {
    devices(options?: CallOptions): Promise<AudioDevice[]>;
    start(recordingOptions: RecordingOptions, options?: CallOptions): Promise<RecordingSnapshot>;
    getCurrent(options?: CallOptions): Promise<RecordingSnapshot | null>;
    get(taskId: string, options?: CallOptions): Promise<RecordingSnapshot>;
    setAudio(
      taskId: string,
      audio: { systemAudio?: AudioTrackOptions; microphone?: AudioTrackOptions },
      options?: CallOptions,
    ): Promise<RecordingSnapshot>;
    setAnnotations(
      taskId: string,
      annotations: Annotation[],
      options?: CallOptions,
    ): Promise<RecordingSnapshot>;
    setSelection(taskId: string, selection: CaptureSelection, options?: CallOptions): Promise<void>;
    pause(taskId: string, options?: CallOptions): Promise<RecordingSnapshot>;
    resume(taskId: string, options?: CallOptions): Promise<RecordingSnapshot>;
    stop(taskId: string, options?: CallOptions): Promise<RecordingResult>;
    cancel(taskId: string, options?: CallOptions): Promise<void>;
    trim(
      request: { assetId: string; segments: Array<{ startMs: number; endMs: number }> },
      options?: CallOptions,
    ): Promise<RecordingResult>;
    history(options?: CallOptions): Promise<{ items: RecordingHistoryItem[] }>;
    deleteHistory(taskId: string, options?: CallOptions): Promise<void>;
  };
}

/** 仅供选区覆盖层使用，按显示器原始分辨率冻结一帧，不包含光标。 */
export async function freezeDisplay(
  { id, bounds }: Pick<CaptureSource, "id" | "bounds">,
  options?: CallOptions,
): Promise<HTMLCanvasElement> {
  const selection = await screen.createSelection(
    { sourceId: id, mode: "display", rect: bounds },
    options,
  );
  const bytes = await callBinary<Uint8Array<ArrayBuffer>>(
    "screen.freezeDisplay",
    { selection },
    new Uint8Array(),
    options,
  );
  const canvas = document.createElement("canvas");
  canvas.width = bounds.width;
  canvas.height = bounds.height;
  const ctx = canvas.getContext("2d", { alpha: false })!;
  const pixels = new Uint8ClampedArray(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  ctx.putImageData(new ImageData(pixels, canvas.width, canvas.height), 0, 0);
  return canvas;
}

export const screen: ScreenAPI = {
  sources: (options) => call("screen.sources", {}, options),
  createSelection: (request, options) =>
    uiCall("screen.createSelection", { selection: request }, options),
  capture: (captureOptions, options) =>
    call("screen.capture", { capture: captureOptions }, options),
  pickColor: (assetId, point, options) => call("screen.pickColor", { assetId, point }, options),
  getDisplays: (options) => call("screen.getDisplays", {}, options),
  getPrimaryDisplay: (options) => call("screen.getPrimaryDisplay", {}, options),
  getCursorPoint: (options) => call("screen.getCursorPoint", {}, options),
  getDisplayNearestPoint: (point, options) =>
    call("screen.getDisplayNearestPoint", { point }, options),
  getDisplayMatching: (rect, options) => call("screen.getDisplayMatching", { rect }, options),
  screenToDipPoint: (point, options) => call("screen.screenToDipPoint", { point }, options),
  dipToScreenPoint: (point, options) => call("screen.dipToScreenPoint", { point }, options),
  screenToDipRect: (rect, options) => call("screen.screenToDipRect", { rect }, options),
  dipToScreenRect: (rect, options) => call("screen.dipToScreenRect", { rect }, options),
  scroll: {
    start: (scrollOptions, options) =>
      call("screen.scroll.start", { capture: scrollOptions }, options),
    get: (taskId, options) => call("screen.scroll.get", { taskId }, options),
    finish: (taskId, options) => call("screen.scroll.finish", { taskId }, options),
    cancel: (taskId, options) => call("screen.scroll.cancel", { taskId }, options),
  },
  record: {
    devices: (options) => call("screen.record.devices", {}, options),
    start: (recordingOptions, options) =>
      call("screen.record.start", { recording: recordingOptions }, options),
    getCurrent: (options) => call("screen.record.getCurrent", {}, options),
    get: (taskId, options) => call("screen.record.get", { taskId }, options),
    setAudio: (taskId, audio, options) =>
      call("screen.record.setAudio", { taskId, tracks: audio }, options),
    setAnnotations: (taskId, annotations, options) =>
      call("screen.record.setAnnotations", { taskId, annotations }, options),
    setSelection: (taskId, selection, options) =>
      call("screen.record.setSelection", { taskId, selection }, options),
    pause: (taskId, options) => call("screen.record.pause", { taskId }, options),
    resume: (taskId, options) => call("screen.record.resume", { taskId }, options),
    stop: (taskId, options) => call("screen.record.stop", { taskId }, options),
    cancel: (taskId, options) => call("screen.record.cancel", { taskId }, options),
    trim: (request, options) => call("screen.record.trim", request, options),
    history: (options) => call("screen.record.history", {}, options),
    deleteHistory: (taskId, options) => call("screen.record.deleteHistory", { taskId }, options),
  },
};
