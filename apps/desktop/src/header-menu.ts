import "./styles/index.css";
import { createApp } from "vue";
import HeaderMenu from "./components/HeaderMenu.vue";
import type { HeaderMenuSetup } from "./lib/header-menu";

const setup = (globalThis as unknown as { __SOL_HEADER_MENU__: HeaderMenuSetup })
  .__SOL_HEADER_MENU__;
document.documentElement.lang = setup.english ? "en" : "zh-CN";
document.documentElement.classList.toggle("dark", setup.theme.snapshot.appearance === "dark");
document.documentElement.dataset.animations = setup.theme.snapshot.reducedMotion ? "off" : "on";
for (const [name, value] of Object.entries(setup.theme.tokens)) {
  document.documentElement.style.setProperty(name, value);
}
createApp(HeaderMenu, { setup }).mount("#app");
