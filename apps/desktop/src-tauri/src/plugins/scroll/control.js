(() => {
  const setup = globalThis.__SOL_SCROLL__;
  const applyTheme = (theme) => {
    for (const [key, value] of Object.entries(theme.tokens))
      document.documentElement.style.setProperty(key, value);
    document.documentElement.classList.toggle("dark", theme.snapshot.appearance === "dark");
  };
  const invoke = (action) =>
    globalThis.__TAURI_INTERNALS__.invoke("scroll_control", {
      request: { taskId: setup.taskId, action },
    });
  const error = (failure) => {
    const label = document.getElementById("error");
    label.hidden = false;
    label.textContent = failure.message || "长图操作失败";
  };
  const mount = () => {
    let state = "capturing";
    applyTheme(setup.theme);
    globalThis.__SOL_APPLY_THEME__ = applyTheme;
    globalThis.__SOL_SCROLL_UPDATE__ = (snapshot) => {
      state = snapshot.state;
      const names = {
        capturing: "采集中",
        stitching: "正在生成",
        completed: "已完成",
        failed: "采集失败",
        cancelled: "已取消",
      };
      document.getElementById("status").textContent =
        `${names[snapshot.state]} · ${snapshot.capturedFrames} 帧 · ${snapshot.height} 像素`;
      document.getElementById("stop").disabled = snapshot.state !== "capturing";
      document.getElementById("restore").disabled = !["completed", "failed"].includes(
        snapshot.state,
      );
      document.getElementById("cancel").textContent =
        snapshot.state === "completed" ? "放弃结果" : "取消长图";
      if (snapshot.error)
        error({
          message:
            snapshot.error === "QUOTA_EXCEEDED"
              ? "已达到高度或容量限制，保留此前已采集内容"
              : "无法完成长图，请重新选择静态内容区域",
        });
    };
    for (const action of ["stop", "cancel", "restore"])
      document.getElementById(action).onclick = () => invoke(action).catch(error);
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && !event.isComposing) {
        event.preventDefault();
        invoke(state === "completed" ? "hide" : "cancel").catch(error);
      }
    });
    invoke("ready").catch(error);
  };
  if (document.readyState === "loading")
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  else mount();
})();
