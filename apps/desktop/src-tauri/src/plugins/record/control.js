(() => {
  const setup = globalThis.__SOL_RECORD__;
  const english = setup.english;
  const labels = english
    ? {
        title: "Screen recording",
        close: "Close",
        audio: "Audio",
        system: "System audio",
        microphone: "Microphone",
        stop: "Stop and preview",
        save: "Save file",
        saved: "Saved",
        hide: "Hide",
        pause: "Pause",
        resume: "Resume",
        cancel: "Cancel recording",
        discard: "Discard result",
        default: "Default device",
        starting: "Preparing",
        recording: "Recording",
        paused: "Paused",
        finalizing: "Finalizing",
        completed: "Ready to save",
        failed: "Recording failed",
        cancelled: "Cancelled",
        failure: "Recording action failed",
      }
    : {
        title: "屏幕录制",
        close: "关闭",
        audio: "音频",
        system: "系统音",
        microphone: "麦克风",
        stop: "停止并预览",
        save: "保存文件",
        saved: "已保存",
        hide: "隐藏",
        pause: "暂停",
        resume: "继续录制",
        cancel: "取消录制",
        discard: "放弃结果",
        default: "默认设备",
        starting: "正在准备",
        recording: "录制中",
        paused: "已暂停",
        finalizing: "正在封装",
        completed: "待保存",
        failed: "录制失败",
        cancelled: "已取消",
        failure: "录制操作失败",
      };
  const applyTheme = (theme) => {
    for (const [key, value] of Object.entries(theme.tokens))
      document.documentElement.style.setProperty(key, value);
    document.documentElement.classList.toggle("dark", theme.snapshot.appearance === "dark");
  };
  const invoke = (action, tracks) =>
    globalThis.__TAURI_INTERNALS__.invoke("record_control", {
      request: { taskId: setup.taskId, action, ...(tracks ? { tracks } : {}) },
    });
  const mount = () => {
    const element = (id) => document.getElementById(id);
    let current = setup.snapshot;
    let busy = false;
    let saved = false;
    let audioSignature = "";
    let previewAsset;
    document.documentElement.lang = english ? "en" : "zh-CN";
    for (const node of document.querySelectorAll("[data-i18n]"))
      node.textContent = labels[node.dataset.i18n];
    element("preview").setAttribute("aria-label", english ? "Recording preview" : "录制预览");
    element("gif").alt = english ? "Recording preview" : "录制预览";
    if (setup.audioError) {
      element("audio-error").hidden = false;
      element("audio-error").textContent = setup.audioError.message || labels.failure;
    }
    for (const kind of ["system", "microphone"]) {
      element(`${kind}-device`).setAttribute(
        "aria-label",
        `${labels[kind]} ${english ? "device" : "设备"}`,
      );
      element(`${kind}-volume`).setAttribute(
        "aria-label",
        `${labels[kind]} ${english ? "volume" : "音量"}`,
      );
      const option = document.createElement("option");
      option.value = "";
      option.textContent = labels.default;
      element(`${kind}-device`).append(option);
      for (const device of setup.devices.filter((device) => device.kind === kind)) {
        const option = document.createElement("option");
        option.value = device.id;
        option.textContent = device.name;
        element(`${kind}-device`).append(option);
      }
    }
    applyTheme(setup.theme);
    globalThis.__SOL_APPLY_THEME__ = applyTheme;
    const failure = (error) => {
      element("error").hidden = false;
      element("error").textContent = error.message || labels.failure;
    };
    globalThis.__SOL_RECORD_ERROR__ = failure;
    const render = (snapshot) => {
      current = snapshot;
      const live = ["recording", "paused"].includes(snapshot.state);
      element("status").textContent =
        `${saved && snapshot.state === "completed" ? labels.saved : labels[snapshot.state]} · ${[Math.floor(snapshot.elapsedMs / 3_600_000), Math.floor(snapshot.elapsedMs / 60_000) % 60, Math.floor(snapshot.elapsedMs / 1000) % 60].map((value) => String(value).padStart(2, "0")).join(":")} · ${(snapshot.byteSize / 1024 / 1024).toFixed(1)} MiB · ${snapshot.format.toUpperCase()}`;
      element("pause").textContent = snapshot.state === "paused" ? labels.resume : labels.pause;
      element("pause").disabled = busy || !live;
      element("stop").disabled = busy || !live;
      element("save").hidden = snapshot.state !== "completed";
      element("save").disabled = busy;
      element("cancel").textContent =
        snapshot.state === "completed" ? labels.discard : labels.cancel;
      element("cancel").disabled = busy || snapshot.state === "cancelled";
      element("close").disabled = busy;
      element("audio").disabled = busy || !live || snapshot.format === "gif" || !!setup.audioError;
      const signature = JSON.stringify([snapshot.systemAudio, snapshot.microphone]);
      if (signature !== audioSignature && !busy) {
        for (const [kind, track] of [
          ["system", snapshot.systemAudio],
          ["microphone", snapshot.microphone],
        ]) {
          element(`${kind}-enabled`).checked = track.enabled;
          element(`${kind}-device`).value = track.deviceId || "";
          element(`${kind}-volume`).value = track.volume ?? 1;
          element(`${kind}-level`).textContent = `${Math.round((track.volume ?? 1) * 100)}%`;
        }
        audioSignature = signature;
      }
      if (snapshot.state === "completed" && snapshot.resultAssetId !== previewAsset) {
        previewAsset = snapshot.resultAssetId;
        element("preview").hidden = false;
        const preview = element(snapshot.format === "gif" ? "gif" : "video");
        preview.hidden = false;
        preview.src = `${setup.pageUrl}/result`;
      }
      if (snapshot.error) failure(snapshot.error);
    };
    const submit = async (action, tracks) => {
      if (busy) return;
      busy = true;
      element("error").hidden = true;
      render(current);
      try {
        const response = await invoke(action, tracks);
        if (response?.taskId) current = response;
        else if (response?.snapshot) {
          current = response.snapshot;
          saved = response.saved;
        }
      } catch (error) {
        failure(error);
        audioSignature = "";
      } finally {
        busy = false;
        render(current);
      }
    };
    globalThis.__SOL_RECORD_UPDATE__ = render;
    for (const action of ["stop", "save", "hide", "cancel", "close"])
      element(action).onclick = () => submit(action);
    element("pause").onclick = () => submit(current.state === "paused" ? "resume" : "pause");
    const tracks = () =>
      Object.fromEntries(
        [
          ["systemAudio", "system"],
          ["microphone", "microphone"],
        ].map(([key, kind]) => [
          key,
          {
            enabled: element(`${kind}-enabled`).checked,
            volume: Number(element(`${kind}-volume`).value),
            ...(element(`${kind}-device`).value
              ? { deviceId: element(`${kind}-device`).value }
              : {}),
          },
        ]),
      );
    for (const kind of ["system", "microphone"]) {
      for (const field of ["enabled", "device", "volume"])
        element(`${kind}-${field}`).onchange = () => submit("audio", tracks());
      element(`${kind}-volume`).oninput = () => {
        element(`${kind}-level`).textContent =
          `${Math.round(Number(element(`${kind}-volume`).value) * 100)}%`;
      };
    }
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && !event.isComposing) {
        event.preventDefault();
        void submit("close");
      }
    });
    render(current);
    invoke("ready")
      .then((snapshot) => {
        if (snapshot?.taskId) render(snapshot);
      })
      .catch(failure);
  };
  if (document.readyState === "loading")
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  else mount();
})();
