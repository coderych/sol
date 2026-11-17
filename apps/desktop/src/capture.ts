import "./styles/index.css";
import { createApp } from "vue";
import ScreenPicker from "./components/ScreenPicker.vue";
import type { PickerSetup } from "./lib/screen-selection";
const setup = (globalThis as unknown as { __SOL_CAPTURE_PICKER__: PickerSetup })
  .__SOL_CAPTURE_PICKER__;
document.documentElement.lang = setup.english ? "en" : "zh-CN";
createApp(ScreenPicker, { setup }).mount("#app");
