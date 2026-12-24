import { createApp } from "vue";
import App from "./App.vue";
import "@sol/ui/styles.css";
import "./style.css";

const app = createApp(App);
app.config.errorHandler = (error) => {
  console.error(error);
  const root = document.getElementById("app");
  if (!root || root.childElementCount) return;
  const panel = document.createElement("pre");
  panel.style.cssText =
    "margin:16px;padding:12px;border-radius:8px;background:#fee;color:#900;font:12px/1.6 ui-monospace,monospace;white-space:pre-wrap";
  panel.textContent = `页面渲染失败：${error instanceof Error ? error.message : String(error)}`;
  root.append(panel);
};
app.mount("#app");
