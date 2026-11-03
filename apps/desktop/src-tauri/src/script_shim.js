(function () {
  "use strict";

  globalThis.__SOL_SCRIPT_BRIDGE__ = {
    invoke(request) {
      __sol_send(JSON.stringify({ type: "bridge", request }));
      const line = __sol_recv();
      if (!line) {
        throw new Error("宿主连接已关闭");
      }
      return JSON.parse(line);
    },
  };

  if (typeof globalThis.AbortSignal === "undefined") {
    class SolAbortSignal {
      constructor() {
        this.aborted = false;
        this._listeners = new Set();
      }
      addEventListener(type, listener) {
        if (type === "abort" && typeof listener === "function") {
          this._listeners.add(listener);
        }
      }
      removeEventListener(type, listener) {
        if (type === "abort") {
          this._listeners.delete(listener);
        }
      }
    }
    class SolAbortController {
      constructor() {
        this.signal = new SolAbortSignal();
      }
      abort() {
        if (this.signal.aborted) {
          return;
        }
        this.signal.aborted = true;
        for (const listener of this.signal._listeners) {
          try {
            listener();
          } catch (_) {
            // 取消监听失败不改变本地取消状态。
          }
        }
        this.signal._listeners.clear();
      }
    }
    globalThis.AbortSignal = SolAbortSignal;
    globalThis.AbortController = SolAbortController;
  }

  if (typeof globalThis.crypto === "undefined") {
    globalThis.crypto = {
      randomUUID() {
        return (
          "req-" +
          Math.floor(__sol_now()) +
          "-" +
          Math.random().toString(16).slice(2)
        );
      },
    };
  }

  if (typeof globalThis.console === "undefined") {
    const emit = (level) => (...args) =>
      __sol_log(
        level,
        args
          .map((value) => {
            if (typeof value === "string") {
              return value;
            }
            try {
              return JSON.stringify(value);
            } catch (_) {
              return String(value);
            }
          })
          .join(" "),
      );
    globalThis.console = {
      log: emit("info"),
      info: emit("info"),
      warn: emit("warn"),
      error: emit("error"),
      debug: emit("debug"),
    };
  }

  globalThis.__SOL_SCRIPT_STATE__ = "idle";
  globalThis.__SOL_SCRIPT_RUN__ = function (contextJson) {
    globalThis.__SOL_SCRIPT_STATE__ = "running";
    let context;
    try {
      context = JSON.parse(contextJson);
    } catch (_) {
      globalThis.__SOL_SCRIPT_STATE__ = "error";
      globalThis.__SOL_SCRIPT_ERROR__ = "调用参数无效";
      return;
    }
    try {
      const dispatch = globalThis.__SOL_SCRIPT_DISPATCH__;
      if (typeof dispatch !== "function") {
        throw new Error("SDK 未加载或未注册脚本调度入口");
      }
      Promise.resolve(dispatch({ type: "invoke", context }))
        .then(() => {
          globalThis.__SOL_SCRIPT_STATE__ = "done";
        })
        .catch((error) => {
          globalThis.__SOL_SCRIPT_STATE__ = "error";
          globalThis.__SOL_SCRIPT_ERROR__ =
            error && error.message ? String(error.message) : "插件执行失败";
        });
    } catch (error) {
      globalThis.__SOL_SCRIPT_STATE__ = "error";
      globalThis.__SOL_SCRIPT_ERROR__ =
        error && error.message ? String(error.message) : "插件执行失败";
    }
  };
})();
