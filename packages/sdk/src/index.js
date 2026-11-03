import { bridge } from "./bridge.js";
import { runtime } from "./runtime.js";
export * from "./errors.js";
export { bridge } from "./bridge.js";
export { runtime } from "./runtime.js";
function params(value) {
  return value;
}
function call(method, value, options) {
  return bridge.call(method, value ? params(value) : undefined, options);
}
function toBytes(value) {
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
function log(level, message, fields) {
  void bridge.call("log.write", params({ level, message, fields: fields ?? null })).catch(() => {
    // 日志失败不能影响插件业务。
  });
}
export const sol = {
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
    onChange(callback) {
      return runtime.onSettingsChange((snapshot) => callback(snapshot));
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
