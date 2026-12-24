(function () {
  const listeners = new Set();
  let nextTimer = 0;
  const timers = new Map();
  globalThis.__SOL_DONE__ = false;
  globalThis.__SOL_TRANSPORT__ = {
    kind: "script",
    invoke(request) {
      __sol_send(
        JSON.stringify({ type: request.method === "commands.ready" ? "ready" : "bridge", request }),
      );
      const response = JSON.parse(__sol_recv());
      if (response.type !== "bridge-result") throw new Error("宿主响应无效");
      return response.response;
    },
    invokeBinary(request, bytes) {
      __sol_send(JSON.stringify({ type: "binary", request, byteLength: bytes.byteLength }));
      __sol_send_bytes(bytes);
      const frame = JSON.parse(__sol_recv());
      if (frame.type !== "binary-result") throw new Error("宿主二进制响应无效");
      if (
        frame.response.ok &&
        (request.method === "assets.read" || request.method === "files.readBinary")
      )
        frame.response.result = new Uint8Array(__sol_recv_bytes(frame.byteLength));
      return frame.response;
    },
    subscribe(callback) {
      listeners.add(callback);
      return () => listeners.delete(callback);
    },
    send(frame) {
      __sol_send(JSON.stringify(frame));
      if (frame.type === "complete" || frame.type === "error") globalThis.__SOL_DONE__ = true;
    },
  };
  globalThis.__SOL_DELIVER__ = (event) => {
    for (const listener of listeners) listener(event);
  };
  globalThis.setTimeout = (callback, delay = 0, ...args) => {
    const timer = ++nextTimer;
    timers.set(timer, { callback: () => callback(...args), at: __sol_now() + Math.max(0, delay) });
    return timer;
  };
  globalThis.clearTimeout = (timer) => timers.delete(timer);
  globalThis.__SOL_TICK__ = () => {
    for (const [id, timer] of timers)
      if (timer.at <= __sol_now()) {
        timers.delete(id);
        timer.callback();
      }
  };
  class AbortSignal {
    constructor() {
      this.aborted = false;
      this.listeners = new Set();
    }
    addEventListener(type, callback) {
      if (type === "abort") this.listeners.add(callback);
    }
    removeEventListener(type, callback) {
      if (type === "abort") this.listeners.delete(callback);
    }
    throwIfAborted() {
      if (this.aborted) throw new Error("CANCELLED");
    }
  }
  globalThis.AbortController = class {
    constructor() {
      this.signal = new AbortSignal();
    }
    abort() {
      if (this.signal.aborted) return;
      this.signal.aborted = true;
      for (const callback of this.signal.listeners) callback();
      this.signal.listeners.clear();
    }
  };
  globalThis.AbortSignal = AbortSignal;
  globalThis.console = Object.fromEntries(
    ["debug", "info", "warn", "error", "log"].map((level) => [level, () => {}]),
  );
})();
