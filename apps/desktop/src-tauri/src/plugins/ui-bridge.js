(function () {
  let clipped = false;
  let clipState = null;
  const applyClip = () => {
    const root = document.documentElement;
    if (!root || !clipState) return;
    // Clip the native sibling surface to viewport coordinates, even on long documents.
    // WebView2 rounds its CSS viewport up at fractional DPI; prefer the native client size.
    clipped = true;
    const { top, bottom } = clipState;
    const width = clipState.width ?? window.innerWidth;
    const height = clipState.height ?? window.innerHeight;
    // A transparent root image prevents body background propagation onto the canvas.
    // Unlike paint containment, this also works on the oldest supported WebKit.
    root.style.backgroundImage = "linear-gradient(transparent, transparent)";
    root.style.backgroundColor = "transparent";
    if (width > 0 && height > 0) {
      root.style.clipPath = `path("M ${top} 0 H ${width - top} A ${top} ${top} 0 0 1 ${width} ${top} V ${height - bottom} A ${bottom} ${bottom} 0 0 1 ${width - bottom} ${height} H ${bottom} A ${bottom} ${bottom} 0 0 1 0 ${height - bottom} V ${top} A ${top} ${top} 0 0 1 ${top} 0 Z")`;
    }
    if (!document.querySelector("style[data-sol-scrollbar]")) {
      const style = document.createElement("style");
      style.dataset.solScrollbar = "";
      style.textContent =
        "*{scrollbar-width:none!important}*::-webkit-scrollbar{display:none!important}";
      root.append(style);
    }
  };
  globalThis.__SOL_SET_CLIP__ = (top, bottom, width, height) => {
    clipState = {
      top,
      bottom,
      width: typeof width === "number" && width > 0 ? width : undefined,
      height: typeof height === "number" && height > 0 ? height : undefined,
    };
    applyClip();
  };
  const refreshViewportClip = () => {
    if (clipState && (clipState.width === undefined || clipState.height === undefined)) {
      applyClip();
    }
  };
  window.addEventListener("resize", refreshViewportClip);
  window.addEventListener("DOMContentLoaded", refreshViewportClip, { once: true });
  let escapeEnabled = true;
  globalThis.__SOL_SET_ESCAPE_ENABLED__ = (value) => {
    escapeEnabled = value;
  };
  const listeners = new Set();
  const pending = [];
  const ackEnter = (event) => {
    if (event && event.type === "enter" && event.payload && event.payload.invocationId) {
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: "enter-" + event.payload.invocationId,
        method: "commands.entered",
        invocationId: event.payload.invocationId,
      });
    }
  };
  globalThis.__SOL_TRANSPORT__ = {
    kind: "ui",
    invoke: (request) => window.__TAURI_INTERNALS__.invoke("plugin_bridge", { request }),
    async invokeBinary(request, bytes) {
      const channel = request.method === "screen.freezeDisplay" && window.chrome?.webview;
      let receive;
      const frame =
        channel &&
        new Promise((resolve) => {
          receive = (event) => {
            if (event.additionalData?.frame !== request.requestId) return;
            const buffer = event.getBuffer();
            try {
              resolve(buffer.slice(0));
            } finally {
              channel.releaseBuffer(buffer);
            }
          };
          channel.addEventListener("sharedbufferreceived", receive);
        });
      try {
        const result = await window.__TAURI_INTERNALS__.invoke("plugin_binary", bytes, {
          headers: { "x-sol-request": encodeURIComponent(JSON.stringify(request)) },
        });
        return {
          requestId: request.requestId,
          ok: true,
          result:
            request.method === "assets.read" ||
            request.method === "files.readBinary" ||
            request.method === "screen.freezeDisplay"
              ? new Uint8Array(frame ? await frame : result)
              : JSON.parse(new TextDecoder().decode(result)),
        };
      } catch (error) {
        return { requestId: request.requestId, ok: false, error };
      } finally {
        if (channel) channel.removeEventListener("sharedbufferreceived", receive);
      }
    },
    subscribe(callback) {
      listeners.add(callback);
      while (pending.length) {
        const event = pending.shift();
        callback(event);
        ackEnter(event);
      }
      return () => listeners.delete(callback);
    },
  };
  // 页面脚本异常只存在于 WebView 控制台里，转给宿主日志才能在白屏时定位。
  const reportPageError = (message, stack) => {
    try {
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: "error-" + Math.random().toString(36).slice(2),
        method: "host.reportError",
        params: { message: String(message ?? ""), stack: String(stack ?? "") },
      });
    } catch {
      // 上报失败不能再抛出，避免遮蔽原始错误。
    }
  };
  globalThis.addEventListener("error", (event) => {
    // 资源加载失败（如 favicon）没有 message，不重复上报。
    if (!event.message) return;
    reportPageError(event.message, event.error && event.error.stack);
  });
  globalThis.addEventListener("unhandledrejection", (event) => {
    const reason = event.reason;
    const message = reason && reason.message ? reason.message : reason;
    reportPageError(message, reason && reason.stack ? reason.stack : "");
  });
  // Vite 开发态编译错误会直接挂载 <vite-error-overlay>，未必触发 window.error；
  // 转发给宿主以便覆盖层异常时及时退出，避免全屏透明窗口锁死桌面点击。
  const reportedViteOverlays = new WeakSet();
  const inspectViteOverlay = (node) => {
    if (!node || node.nodeType !== 1 || node.tagName !== "VITE-ERROR-OVERLAY") return;
    if (reportedViteOverlays.has(node)) return;
    reportedViteOverlays.add(node);
    const root = node.shadowRoot;
    const messageEl = root && root.querySelector(".message-body");
    const text =
      (messageEl && messageEl.textContent) || (root && root.textContent) || "Vite 编译错误";
    reportPageError(text.trim(), "");
  };
  new MutationObserver((mutations) => {
    for (const mutation of mutations) {
      for (const node of mutation.addedNodes) inspectViteOverlay(node);
    }
  }).observe(document, { childList: true, subtree: true });
  const dispatchDefaultAction = ({ action, source }) => {
    if (action === "escape" && !escapeEnabled) return;
    const method =
      action === "escape"
        ? "window.escape"
        : action === "toggleDetached"
          ? "window.toggleDetached"
          : null;
    if (!method) return;
    // 取消对象只在插件 WebView 内创建，Header 经 IPC 传来的数据也走同一次同步分发。
    const payload = Object.assign(new Event("default-action", { cancelable: true }), {
      action,
      source,
    });
    for (const callback of listeners) {
      try {
        callback({ type: "default-action", payload });
      } catch (error) {
        console.error("插件默认动作监听器异常", error);
      }
    }
    if (!payload.defaultPrevented)
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: action === "escape" ? "escape" : crypto.randomUUID(),
        method,
        params: {},
      });
  };
  globalThis.__SOL_DELIVER__ = (event) => {
    // 按键默认动作不能排队到 SDK 初始化后重放；没有监听器时直接执行默认行为。
    if (event.type === "default-action") return dispatchDefaultAction(event.payload);
    if (!listeners.size) pending.push(event);
    else {
      for (const callback of listeners) callback(event);
      ackEnter(event);
    }
  };
  let theme;
  let appliedTheme;
  const ensureThemeStyle = () => {
    const root = document.documentElement;
    if (!root) return null;
    let style = document.querySelector("style[data-sol-host-theme]");
    if (!style) {
      style = document.createElement("style");
      style.dataset.solHostTheme = "";
    }
    const target = document.head || root;
    if (style.parentNode !== target || target.firstChild !== style) target.prepend(style);
    return style;
  };
  const applyTheme = () => {
    const root = document.documentElement;
    if (!root || !theme) return;
    // 宿主主题作为最低优先级的默认样式注入 <head> 首位，允许插件样式表自由覆盖。
    const style = ensureThemeStyle();
    if (style) {
      const transparentRoot = clipped || Boolean(globalThis.__SOL_TRANSPARENT__);
      const declarations = Object.entries(theme.tokens)
        .map(([name, value]) => `${name}:${value};`)
        .join("");
      const nextCss = `:where(:root){${declarations}color-scheme:${theme.snapshot.appearance};background-color:${transparentRoot ? "transparent" : "var(--background)"};color:var(--foreground);font-family:var(--font-sans);}`;
      if (style.textContent !== nextCss) style.textContent = nextCss;
    }
    root.classList.toggle("dark", theme.snapshot.appearance === "dark");
    if (clipped || globalThis.__SOL_TRANSPARENT__) root.style.backgroundColor = "transparent";
    root.dataset.solReducedMotion = String(theme.snapshot.reducedMotion);
    if (appliedTheme && JSON.stringify(appliedTheme) !== JSON.stringify(theme.snapshot))
      globalThis.__SOL_DELIVER__({ type: "theme", payload: theme.snapshot });
    appliedTheme = theme.snapshot;
  };
  globalThis.__SOL_APPLY_THEME__ = (next) => {
    theme = next;
    applyTheme();
  };
  if (!document.head) {
    const observer = new MutationObserver(() => {
      if (document.head) {
        observer.disconnect();
        applyClip();
        applyTheme();
      } else if (document.documentElement) {
        applyClip();
        if (!document.querySelector("style[data-sol-host-theme]")) {
          applyTheme();
        }
      }
    });
    observer.observe(document, { childList: true, subtree: true });
  }
  // 防止全局快捷键（如 Alt+A / Alt+S）秒开窗口后，松开 Alt 键触发 WebView2/Chromium 菜单焦点模式，
  // 导致第一下 Escape 被浏览器吞掉而不是关闭覆盖层。
  window.addEventListener(
    "keyup",
    (event) => {
      if (event.key === "Alt") {
        event.preventDefault();
      }
    },
    true,
  );
  window.addEventListener("keydown", (event) => {
    if (
      (event.ctrlKey || event.metaKey) &&
      !event.altKey &&
      !event.shiftKey &&
      !event.defaultPrevented &&
      event.key.toLowerCase() === "d" &&
      !event.isComposing &&
      !event.repeat
    ) {
      event.preventDefault();
      dispatchDefaultAction({ action: "toggleDetached", source: "content" });
      return;
    }
  });
  window.addEventListener(
    "keydown",
    (event) => {
      if (
        escapeEnabled &&
        event.key === "Escape" &&
        !event.isComposing &&
        event.keyCode !== 229 &&
        !event.defaultPrevented &&
        !event.repeat
      ) {
        if (
          document.querySelector(
            '[data-slot="dropdown-menu-content"],[data-slot="dialog-content"],[data-slot="alert-dialog-content"],[data-slot="select-content"]',
          )
        )
          return;
        // 普通 keydown 的旧关闭回调仍被隔离；插件通过 default-action 明确取消宿主导航。
        event.preventDefault();
        event.stopPropagation();
        dispatchDefaultAction({ action: "escape", source: "content" });
      }
    },
    true,
  );
  window.addEventListener("contextmenu", (event) => {
    if (event.defaultPrevented) return;
    // 插件页不提供宿主右键菜单，同时阻止 WebView 默认菜单。
    event.preventDefault();
  });
  const resizeEdge = 6;
  const resizeCursors = {
    North: "n-resize",
    South: "s-resize",
    East: "e-resize",
    West: "w-resize",
    NorthEast: "ne-resize",
    NorthWest: "nw-resize",
    SouthEast: "se-resize",
    SouthWest: "sw-resize",
  };
  const resizeDirection = (x, y) => {
    const width = window.innerWidth;
    const height = window.innerHeight;
    const left = x <= resizeEdge;
    const right = x >= width - resizeEdge;
    const top = globalThis.__SOL_EDGE_RESIZE_TOP__ && y <= resizeEdge;
    const bottom = y >= height - resizeEdge;
    if (top && left) return "NorthWest";
    if (top && right) return "NorthEast";
    if (bottom && left) return "SouthWest";
    if (bottom && right) return "SouthEast";
    if (top) return "North";
    if (bottom) return "South";
    if (left) return "West";
    if (right) return "East";
    return null;
  };
  window.addEventListener(
    "pointermove",
    (event) => {
      if (!globalThis.__SOL_EDGE_RESIZE__) return;
      const direction = resizeDirection(event.clientX, event.clientY);
      document.documentElement.style.cursor = direction ? (resizeCursors[direction] ?? "") : "";
    },
    true,
  );
  window.addEventListener(
    "pointerdown",
    (event) => {
      if (!globalThis.__SOL_EDGE_RESIZE__ || event.button !== 0 || !event.isPrimary) return;
      const direction = resizeDirection(event.clientX, event.clientY);
      if (!direction) return;
      event.preventDefault();
      event.stopPropagation();
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: crypto.randomUUID(),
        method: "window.startResize",
        params: { direction },
      });
    },
    true,
  );
  window.addEventListener("blur", () => {
    document.documentElement.style.cursor = "";
  });
})();
