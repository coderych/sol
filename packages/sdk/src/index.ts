import type {
  ActionResult,
  ActionHandler,
  Annotation,
  AssetInfo,
  AssetUrl,
  AudioDevice,
  AudioTrackOptions,
  CallOptions,
  CapabilityStatus,
  CaptureOptions,
  CaptureSelection,
  CaptureSource,
  ClipboardContent,
  ClipboardHistoryItem,
  Color,
  CommandCall,
  CommandOpenResult,
  ConfirmOptions,
  ExportOptions,
  ExportResult,
  HistoryPage,
  HistoryQuery,
  HostInfo,
  HttpRequest,
  HttpResponse,
  IconAsset,
  IconRequest,
  ImageBytes,
  ImageEdit,
  ImageInput,
  InvocationContext,
  JsonObject,
  JsonValue,
  LocalIpOptions,
  NetworkInterface,
  OcrOptions,
  OcrResult,
  PasteResult,
  Point,
  Presentation,
  ProcessEntry,
  ProcessQuery,
  ProcessRef,
  RecordingOptions,
  RecordingResult,
  RecordingSnapshot,
  ScrollCaptureOptions,
  ScrollCaptureState,
  SettingsSnapshot,
  SettingsWriteOptions,
  SubInputEvent,
  SubInputOptions,
  TerminateResult,
  ThemeSnapshot,
  ToastOptions,
  Unsubscribe,
} from "@sol/core/contracts";
import { bridge } from "./bridge.ts";
import { runtime } from "./runtime.ts";

export * from "./errors.ts";
export { bridge } from "./bridge.ts";
export { runtime, SDK_VERSION, API_VERSION } from "./runtime.ts";
export type * from "@sol/core/contracts";

function params(value: Record<string, unknown>): JsonObject {
  return value as unknown as JsonObject;
}

function call<T>(
  method: string,
  value?: Record<string, unknown>,
  options?: CallOptions,
): Promise<T> {
  return bridge.call(method, value ? params(value) : undefined, options) as Promise<T>;
}

function toBytes(value: unknown): Uint8Array {
  if (typeof value === "string") {
    const binary = atob(value);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) {
      bytes[index] = binary.charCodeAt(index);
    }
    return bytes;
  }
  return new Uint8Array();
}

export interface SolAPI {
  host: {
    getInfo(options?: CallOptions): Promise<HostInfo>;
    getCapabilities(features: string[], options?: CallOptions): Promise<CapabilityStatus[]>;
    requestOsPermission(feature: string, options?: CallOptions): Promise<CapabilityStatus>;
    onThemeChange(callback: (theme: ThemeSnapshot) => void): Unsubscribe;
  };
  commands: {
    register(handler: string, callback: ActionHandler): Unsubscribe;
    ready(): Promise<void>;
    open(commandId: string, call?: CommandCall, options?: CallOptions): Promise<CommandOpenResult>;
    call(commandId: string, call?: CommandCall, options?: CallOptions): Promise<ActionResult>;
    complete(invocationId: string): Promise<void>;
  };
  lifecycle: {
    onEnter(callback: (context: InvocationContext) => void | Promise<void>): Unsubscribe;
    onVisibilityChange(callback: (visible: boolean) => void): Unsubscribe;
    onPresentationChange(callback: (presentation: Presentation) => void): Unsubscribe;
    onLeave(
      callback: (reason: "replaced" | "returned" | "closed" | "disabled") => void,
    ): Unsubscribe;
    onDispose(callback: () => void): Unsubscribe;
  };
  ui: {
    setSubInput(options: SubInputOptions | null): Promise<void>;
    onSubInput(callback: (event: SubInputEvent) => void): Unsubscribe;
    toast(options: ToastOptions): Promise<void>;
    confirm(options: ConfirmOptions): Promise<boolean>;
  };
  window: {
    hide(): Promise<void>;
    show(): Promise<void>;
    close(): Promise<void>;
    detach(): Promise<void>;
    setAlwaysOnTop(value: boolean): Promise<void>;
    pinImage(assetId: string, options?: CallOptions): Promise<{ sessionId: string }>;
  };
  settings: {
    get<T extends JsonObject = JsonObject>(options?: CallOptions): Promise<SettingsSnapshot<T>>;
    set<T extends JsonObject>(
      values: T,
      options: SettingsWriteOptions,
    ): Promise<SettingsSnapshot<T>>;
    reset(options: SettingsWriteOptions): Promise<SettingsSnapshot<JsonObject>>;
    onChange<T extends JsonObject = JsonObject>(
      callback: (snapshot: SettingsSnapshot<T>) => void,
    ): Unsubscribe;
    hasSecret(field: string, options?: CallOptions): Promise<boolean>;
    setSecret(field: string, value: string, options?: CallOptions): Promise<void>;
    getSecret(field: string, options?: CallOptions): Promise<string | null>;
    removeSecret(field: string, options?: CallOptions): Promise<void>;
  };
  storage: {
    get<T extends JsonValue = JsonValue>(key: string, options?: CallOptions): Promise<T | null>;
    set(key: string, value: JsonValue, options?: CallOptions): Promise<void>;
    remove(key: string, options?: CallOptions): Promise<void>;
    keys(prefix?: string, options?: CallOptions): Promise<string[]>;
  };
  icons: { resolve(request: IconRequest, options?: CallOptions): Promise<IconAsset> };
  assets: {
    info(assetId: string, options?: CallOptions): Promise<AssetInfo>;
    read(assetId: string, options?: CallOptions): Promise<Uint8Array>;
    getUrl(assetId: string, options?: CallOptions): Promise<AssetUrl>;
    createImage(image: ImageBytes, options?: CallOptions): Promise<ImageInput>;
    editImage(assetId: string, edit: ImageEdit, options?: CallOptions): Promise<ImageInput>;
    retain(assetId: string): Promise<void>;
    release(assetId: string): Promise<void>;
    export(
      assetId: string,
      exportOptions: ExportOptions,
      options?: CallOptions,
    ): Promise<ExportResult>;
  };
  clipboard: {
    read(options?: CallOptions): Promise<ClipboardContent | null>;
    write(content: ClipboardContent, options?: CallOptions): Promise<void>;
    writeText(text: string, options?: CallOptions): Promise<void>;
    writeImage(assetId: string, options?: CallOptions): Promise<void>;
    writePaths(
      items: import("@sol/core/contracts").PathItem[],
      options?: CallOptions,
    ): Promise<void>;
    onChange(callback: () => void): Unsubscribe;
    paste(itemId: string, options?: CallOptions): Promise<PasteResult>;
    history: {
      list(query?: HistoryQuery, options?: CallOptions): Promise<HistoryPage>;
      get(itemId: string, options?: CallOptions): Promise<ClipboardHistoryItem | null>;
      remove(itemIds: string[], options?: CallOptions): Promise<void>;
      pin(itemId: string, pinned: boolean, options?: CallOptions): Promise<void>;
      onChange(callback: () => void): Unsubscribe;
    };
  };
  network: {
    interfaces(options?: CallOptions): Promise<NetworkInterface[]>;
    getLocalIp(selection?: LocalIpOptions, options?: CallOptions): Promise<string>;
  };
  browser: { open(url: string, options?: CallOptions): Promise<void> };
  http: { request(request: HttpRequest, options?: CallOptions): Promise<HttpResponse> };
  process: {
    list(query?: ProcessQuery, options?: CallOptions): Promise<ProcessEntry[]>;
    terminate(
      process: ProcessRef,
      mode?: "graceful" | "force",
      options?: CallOptions,
    ): Promise<TerminateResult>;
  };
  system: {
    run(action: "lock" | "sleep" | "empty-recycle-bin", options?: CallOptions): Promise<void>;
  };
  screen: {
    sources(options?: CallOptions): Promise<CaptureSource[]>;
    select(
      mode: "region" | "window" | "display",
      options?: CallOptions,
    ): Promise<CaptureSelection | null>;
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
  };
  ocr: { recognize(assetId: string, ocr?: OcrOptions, options?: CallOptions): Promise<OcrResult> };
  log: {
    debug(message: string, fields?: JsonObject): void;
    info(message: string, fields?: JsonObject): void;
    warn(message: string, fields?: JsonObject): void;
    error(message: string, fields?: JsonObject): void;
  };
}

function log(level: string, message: string, fields?: JsonObject): void {
  void bridge.call("log.write", params({ level, message, fields: fields ?? null })).catch(() => {
    // 日志失败不能影响插件业务。
  });
}

export const sol: SolAPI = {
  host: {
    getInfo: (options) => call("host.info", undefined, options),
    getCapabilities: (features, options) => call("host.capabilities", { features }, options),
    requestOsPermission: (feature, options) =>
      call("host.request-os-permission", { feature }, options),
    onThemeChange: (callback) => runtime.onThemeChange(callback),
  },
  commands: {
    register: (handler, callback) => runtime.register(handler, callback),
    ready: () => runtime.ready(),
    open: (commandId, callArgs, options) =>
      call("commands.open", { ...callArgs, commandId }, options),
    call: (commandId, callArgs, options) =>
      call("commands.call", { ...callArgs, commandId }, options),
    complete: (invocationId) => call("commands.complete", { invocationId }, { invocationId }),
  },
  lifecycle: {
    onEnter: (callback) => runtime.onEnter(callback),
    onVisibilityChange: (callback) => runtime.onVisibilityChange(callback),
    onPresentationChange: (callback) => runtime.onPresentationChange(callback),
    onLeave: (callback) => runtime.onLeave(callback),
    onDispose: (callback) => runtime.onDispose(callback),
  },
  ui: {
    setSubInput: (options) => call("ui.set-sub-input", { options }),
    onSubInput: (callback) => runtime.onSubInput(callback),
    toast: (options) => call("ui.toast", { options }),
    confirm: (options) => call("ui.confirm", { options }),
  },
  window: {
    hide: () => call("window.hide"),
    show: () => call("window.show"),
    close: () => call("window.close"),
    detach: () => call("window.detach"),
    setAlwaysOnTop: (value) => call("window.set-always-on-top", { value }),
    pinImage: (assetId, options) => call("window.pin-image", { assetId }, options),
  },
  settings: {
    get: (options) => call("settings.get", undefined, options),
    set: (values, options) =>
      call("settings.set", { values, expectedRevision: options.expectedRevision }, options),
    reset: (options) =>
      call("settings.reset", { expectedRevision: options.expectedRevision }, options),
    onChange<T extends JsonObject = JsonObject>(
      callback: (snapshot: SettingsSnapshot<T>) => void,
    ): Unsubscribe {
      return runtime.onSettingsChange((snapshot) => callback(snapshot as SettingsSnapshot<T>));
    },
    hasSecret: (field, options) => call("settings.has-secret", { field }, options),
    setSecret: (field, value, options) => call("settings.set-secret", { field, value }, options),
    getSecret: (field, options) => call("settings.get-secret", { field }, options),
    removeSecret: (field, options) => call("settings.remove-secret", { field }, options),
  },
  storage: {
    get: (key, options) => call("storage.get", { key }, options),
    set: (key, value, options) => call("storage.set", { key, value }, options),
    remove: (key, options) => call("storage.remove", { key }, options),
    keys: (prefix, options) => call("storage.keys", { prefix: prefix ?? "" }, options),
  },
  icons: {
    resolve: (request, options) => call("icons.resolve", { request }, options),
  },
  assets: {
    info: (assetId, options) => call("assets.info", { assetId }, options),
    read: async (assetId, options) => toBytes(await call("assets.read", { assetId }, options)),
    getUrl: (assetId, options) => call("assets.get-url", { assetId }, options),
    createImage: (image, options) => call("assets.create-image", { image }, options),
    editImage: (assetId, edit, options) => call("assets.edit-image", { assetId, edit }, options),
    retain: (assetId) => call("assets.retain", { assetId }),
    release: (assetId) => call("assets.release", { assetId }),
    export: (assetId, exportOptions, options) =>
      call("assets.export", { assetId, exportOptions }, options),
  },
  clipboard: {
    read: (options) => call("clipboard.read", undefined, options),
    write: (content, options) => call("clipboard.write", { content }, options),
    writeText: (text, options) => call("clipboard.write-text", { text }, options),
    writeImage: (assetId, options) => call("clipboard.write-image", { assetId }, options),
    writePaths: (items, options) => call("clipboard.write-paths", { items }, options),
    onChange: (callback) => runtime.onClipboardChange(callback),
    paste: (itemId, options) => call("clipboard.paste", { itemId }, options),
    history: {
      list: (query, options) => call("clipboard.history.list", { query: query ?? {} }, options),
      get: (itemId, options) => call("clipboard.history.get", { itemId }, options),
      remove: (itemIds, options) => call("clipboard.history.remove", { itemIds }, options),
      pin: (itemId, pinned, options) => call("clipboard.history.pin", { itemId, pinned }, options),
      onChange: (callback) => runtime.onClipboardChange(callback),
    },
  },
  network: {
    interfaces: (options) => call("network.interfaces", undefined, options),
    getLocalIp: (selection, options) =>
      call("network.get-local-ip", { selection: selection ?? {} }, options),
  },
  browser: {
    open: (url, options) => call("browser.open", { url }, options),
  },
  http: {
    request: (request, options) => call("http.request", { request }, options),
  },
  process: {
    list: (query, options) => call("process.list", { query: query ?? {} }, options),
    terminate: (process, mode, options) =>
      call("process.terminate", { process, mode: mode ?? "graceful" }, options),
  },
  system: {
    run: (action, options) => call("system.run", { action }, options),
  },
  screen: {
    sources: (options) => call("screen.sources", undefined, options),
    select: (mode, options) => call("screen.select", { mode }, options),
    capture: (capture, options) => call("screen.capture", { capture }, options),
    pickColor: (assetId, point, options) => call("screen.pick-color", { assetId, point }, options),
    scroll: {
      start: (capture, options) => call("screen.scroll.start", { capture }, options),
      get: (taskId, options) => call("screen.scroll.get", { taskId }, options),
      finish: (taskId, options) => call("screen.scroll.finish", { taskId }, options),
      cancel: (taskId) => call("screen.scroll.cancel", { taskId }),
      onProgress: () => () => undefined,
    },
    record: {
      devices: (options) => call("screen.record.devices", undefined, options),
      start: (recording, options) => call("screen.record.start", { recording }, options),
      getCurrent: (options) => call("screen.record.get-current", undefined, options),
      get: (taskId, options) => call("screen.record.get", { taskId }, options),
      setAudio: (taskId, tracks) => call("screen.record.set-audio", { taskId, tracks }),
      setAnnotations: (taskId, annotations) =>
        call("screen.record.set-annotations", { taskId, annotations }),
      pause: (taskId) => call("screen.record.pause", { taskId }),
      resume: (taskId) => call("screen.record.resume", { taskId }),
      stop: (taskId, options) => call("screen.record.stop", { taskId }, options),
      cancel: (taskId) => call("screen.record.cancel", { taskId }),
      onProgress: () => () => undefined,
    },
  },
  ocr: {
    recognize: (assetId, ocr, options) =>
      call("ocr.recognize", { assetId, options: ocr ?? {} }, options),
  },
  log: {
    debug: (message, fields) => log("debug", message, fields),
    info: (message, fields) => log("info", message, fields),
    warn: (message, fields) => log("warn", message, fields),
    error: (message, fields) => log("error", message, fields),
  },
};

export default sol;
