// 宿主注入初始主题，插件页面用 .dark 与 color-scheme 跟随深浅色；切换主题时由宿主调用。
(() => {
  const apply = (appearance) => {
    const root = document.documentElement;
    if (!root) return;
    const dark = appearance === "dark";
    root.classList.toggle("dark", dark);
    root.style.colorScheme = dark ? "dark" : "light";
  };
  window.__SOL_SET_THEME__ = apply;
  const initial = () => apply(window.__SOL_HOST_THEME__);
  if (document.documentElement) {
    initial();
  } else {
    document.addEventListener("DOMContentLoaded", initial, { once: true });
  }
})();
// 宿主不设置页面 padding；隐藏原生滚动条，插件用共享 UI 的 ScrollArea。
window.addEventListener(
  "DOMContentLoaded",
  () => {
    const style = document.createElement("style");
    style.textContent =
      "html,body{margin:0;height:100%}*{scrollbar-width:none!important}*::-webkit-scrollbar{width:0!important;height:0!important;display:none!important}";
    document.head.append(style);
  },
  { once: true },
);
// 在插件脚本之前安装，Esc 是宿主行为，不依赖插件 SDK 或框架。
window.addEventListener(
  "keydown",
  (event) => {
    if (event.key !== "Escape" || event.isComposing) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    void window.__TAURI_INTERNALS__
      .invoke("plugin_bridge", {
        request: {
          requestId: `host-escape-${Date.now()}`,
          method: "window.close",
          params: {},
        },
      })
      .catch(() => {});
  },
  true,
);
