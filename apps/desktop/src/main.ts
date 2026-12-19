import "./styles/index.css";

import { createApp } from "vue";
import App from "./App.vue";

document.documentElement.dataset.platform = /Win/i.test(navigator.userAgent)
  ? "windows"
  : /Mac/i.test(navigator.userAgent)
    ? "macos"
    : "linux";

createApp(App).mount("#app");
