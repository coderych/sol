import type {
  Unsubscribe,
  CallOptions,
  Point,
  Color,
  ImageInput,
  Annotation,
  CaptureSource,
  CaptureSelectionRequest,
  CaptureSelection,
  CaptureOptions,
  ScrollCaptureOptions,
  ScrollCaptureState,
  AudioDevice,
  AudioTrackOptions,
  RecordingOptions,
  RecordingSnapshot,
  RecordingResult,
} from "@sol/core";
import { call } from "../core/bridge.js";
import { on } from "../core/bridge.js";

export interface ScreenAPI {
  sources(options?: CallOptions): Promise<CaptureSource[]>;
  select(
    mode: "region" | "window" | "display",
    options?: CallOptions & { includeCursor?: boolean },
  ): Promise<CaptureSelection | null>;
  createSelection(
    selection: CaptureSelectionRequest,
    options: CallOptions,
  ): Promise<CaptureSelection>;
  capture(capture: CaptureOptions, options?: CallOptions): Promise<ImageInput>;
  pickColor(assetId: string, point: Point, options?: CallOptions): Promise<Color>;
  scroll: {
    start(capture: ScrollCaptureOptions, options?: CallOptions): Promise<ScrollCaptureState>;
    get(taskId: string, options?: CallOptions): Promise<ScrollCaptureState>;
    finish(taskId: string, options?: CallOptions): Promise<ImageInput>;
    cancel(taskId: string): Promise<void>;
    onProgress(taskId: string, callback: (state: ScrollCaptureState) => void): Unsubscribe;
  };
  record: {
    devices(options?: CallOptions): Promise<AudioDevice[]>;
    start(recording: RecordingOptions, options?: CallOptions): Promise<RecordingSnapshot>;
    getCurrent(options?: CallOptions): Promise<RecordingSnapshot | null>;
    get(taskId: string, options?: CallOptions): Promise<RecordingSnapshot>;
    setAudio(
      taskId: string,
      tracks: { systemAudio: AudioTrackOptions; microphone: AudioTrackOptions },
    ): Promise<RecordingSnapshot>;
    setAnnotations(taskId: string, annotations: Annotation[]): Promise<void>;
    pause(taskId: string): Promise<RecordingSnapshot>;
    resume(taskId: string): Promise<RecordingSnapshot>;
    stop(taskId: string, options?: CallOptions): Promise<RecordingResult>;
    cancel(taskId: string): Promise<void>;
    onProgress(taskId: string, callback: (state: RecordingSnapshot) => void): Unsubscribe;
  };
}

export const screen: ScreenAPI = {
  sources: (options) => call("screen.sources", {}, options),
  select: (mode, options) =>
    call(
      "screen.select",
      {
        mode,
        ...(options?.includeCursor === undefined ? {} : { includeCursor: options.includeCursor }),
      },
      options,
    ),
  createSelection: (selection, options) => call("screen.createSelection", { selection }, options),
  capture: (capture, options) => call("screen.capture", { capture }, options),
  pickColor: (assetId, point, options) => call("screen.pickColor", { assetId, point }, options),
  scroll: {
    start: (capture, options) => call("screen.scroll.start", { capture }, options),
    get: (taskId, options) => call("screen.scroll.get", { taskId }, options),
    finish: (taskId, options) => call("screen.scroll.finish", { taskId }, options),
    cancel: (taskId) => call("screen.scroll.cancel", { taskId }),
    onProgress: (taskId, callback) =>
      on<ScrollCaptureState>("scroll-progress", (state) => {
        if (state.taskId === taskId) callback(state);
      }),
  },
  record: {
    devices: (options) => call("screen.record.devices", {}, options),
    start: (recording, options) => call("screen.record.start", { recording }, options),
    getCurrent: (options) => call("screen.record.getCurrent", {}, options),
    get: (taskId, options) => call("screen.record.get", { taskId }, options),
    setAudio: (taskId, tracks) => call("screen.record.setAudio", { taskId, tracks }),
    setAnnotations: (taskId, annotations) =>
      call("screen.record.setAnnotations", { taskId, annotations }),
    pause: (taskId) => call("screen.record.pause", { taskId }),
    resume: (taskId) => call("screen.record.resume", { taskId }),
    stop: (taskId, options) => call("screen.record.stop", { taskId }, options),
    cancel: (taskId) => call("screen.record.cancel", { taskId }),
    onProgress: (taskId, callback) =>
      on<RecordingSnapshot>("record-progress", (state) => {
        if (state.taskId === taskId) callback(state);
      }),
  },
};
