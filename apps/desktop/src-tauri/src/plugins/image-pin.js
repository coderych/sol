(function () {
  globalThis.__SOL_DELIVER__ = () => {};
  const setup = globalThis.__SOL_PIN_IMAGE__;
  let theme = setup.theme;
  const applyTheme = () => {
    if (!document.documentElement) return;
    const root = document.documentElement;
    for (const [name, value] of Object.entries(theme.tokens)) root.style.setProperty(name, value);
    root.classList.toggle("dark", theme.snapshot.appearance === "dark");
    root.style.colorScheme = theme.snapshot.appearance;
    root.style.color = "var(--foreground)";
    root.style.fontFamily = "var(--font-sans)";
  };
  globalThis.__SOL_APPLY_THEME__ = (next) => {
    theme = next;
    applyTheme();
  };
  applyTheme();
  const send = (action) => window.__TAURI_INTERNALS__.invoke("image_pin", { action });
  document.addEventListener(
    "DOMContentLoaded",
    () => {
      applyTheme();
      const image = document.getElementById("image");
      image.alt = setup.name;
      image.onload = () => {
        const action =
          image.naturalWidth === setup.width && image.naturalHeight === setup.height
            ? "ready"
            : "failed";
        void send(action).catch(() => {
          void send("failed").catch(() => {});
        });
      };
      image.onerror = () => {
        void send("failed").catch(() => {});
      };
      image.src = setup.url;
    },
    { once: true },
  );
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      void send("close").catch(() => {});
    }
  });
})();
