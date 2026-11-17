(function () {
  let clipped = false;
  globalThis.__SOL_SET_CLIP__ = (top, bottom, width, height) => {
    // Clip the native sibling surface to viewport coordinates, even on long documents.
    // WebView2 rounds its CSS viewport up at fractional DPI; use the native client size.
    const root = document.documentElement;
    clipped = true;
    // A transparent root image prevents body background propagation onto the canvas.
    // Unlike paint containment, this also works on the oldest supported WebKit.
    root.style.backgroundImage = "linear-gradient(transparent, transparent)";
    root.style.backgroundColor = "transparent";
    root.style.clipPath = `path("M ${top} 0 H ${width - top} A ${top} ${top} 0 0 1 ${width} ${top} V ${height - bottom} A ${bottom} ${bottom} 0 0 1 ${width - bottom} ${height} H ${bottom} A ${bottom} ${bottom} 0 0 1 0 ${height - bottom} V ${top} A ${top} ${top} 0 0 1 ${top} 0 Z")`;
    if (!document.querySelector("style[data-sol-scrollbar]")) {
      const style = document.createElement("style");
      style.dataset.solScrollbar = "";
      style.textContent =
        "*{scrollbar-width:none!important}*::-webkit-scrollbar{display:none!important}";
      root.append(style);
    }
  };
  let escapeEnabled = true;
  globalThis.__SOL_SET_ESCAPE_ENABLED__ = (value) => {
    escapeEnabled = value;
  };
  const listeners = new Set();
  const pending = [];
  globalThis.__SOL_TRANSPORT__ = {
    kind: "ui",
    invoke: (request) => window.__TAURI_INTERNALS__.invoke("plugin_bridge", { request }),
    async invokeBinary(request, bytes) {
      try {
        const result = await window.__TAURI_INTERNALS__.invoke("plugin_binary", bytes, {
          headers: { "x-sol-request": encodeURIComponent(JSON.stringify(request)) },
        });
        return {
          requestId: request.requestId,
          ok: true,
          result:
            request.method === "assets.read"
              ? new Uint8Array(result)
              : JSON.parse(new TextDecoder().decode(result)),
        };
      } catch (error) {
        return { requestId: request.requestId, ok: false, error };
      }
    },
    subscribe(callback) {
      listeners.add(callback);
      while (pending.length) callback(pending.shift());
      return () => listeners.delete(callback);
    },
  };
  globalThis.__SOL_DELIVER__ = (event) => {
    if (!listeners.size) pending.push(event);
    else {
      for (const callback of listeners) callback(event);
      if (event.type === "enter")
        void globalThis.__SOL_TRANSPORT__.invoke({
          requestId: "enter-" + event.payload.invocationId,
          method: "commands.entered",
          invocationId: event.payload.invocationId,
        });
    }
  };
  let theme;
  let appliedTheme;
  const applyTheme = () => {
    const root = document.documentElement;
    if (!root || !theme) return;
    for (const [name, value] of Object.entries(theme.tokens)) root.style.setProperty(name, value);
    root.classList.toggle("dark", theme.snapshot.appearance === "dark");
    root.style.colorScheme = theme.snapshot.appearance;
    root.style.backgroundColor = clipped ? "transparent" : "var(--background)";
    root.style.color = "var(--foreground)";
    root.style.fontFamily = "var(--font-sans)";
    root.dataset.solReducedMotion = String(theme.snapshot.reducedMotion);
    if (appliedTheme && JSON.stringify(appliedTheme) !== JSON.stringify(theme.snapshot))
      globalThis.__SOL_DELIVER__({ type: "theme", payload: theme.snapshot });
    appliedTheme = theme.snapshot;
  };
  globalThis.__SOL_APPLY_THEME__ = (next) => {
    theme = next;
    applyTheme();
  };
  if (!document.documentElement) {
    const observer = new MutationObserver(() => {
      if (document.documentElement) {
        applyTheme();
        observer.disconnect();
      }
    });
    observer.observe(document, { childList: true });
  }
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
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: crypto.randomUUID(),
        method: "window.toggleDetached",
        params: {},
      });
      return;
    }
    if (
      escapeEnabled &&
      event.key === "Escape" &&
      !event.isComposing &&
      event.keyCode !== 229 &&
      !event.defaultPrevented &&
      !event.repeat
    ) {
      event.preventDefault();
      void globalThis.__SOL_TRANSPORT__.invoke({
        requestId: "escape",
        method: "window.escape",
        params: {},
      });
    }
  });
  window.addEventListener("contextmenu", (event) => {
    if (event.defaultPrevented) return;
    event.preventDefault();
    void globalThis.__SOL_TRANSPORT__.invoke({
      requestId: crypto.randomUUID(),
      method: "window.menu",
      params: { x: event.clientX, y: event.clientY },
    });
  });
})();
