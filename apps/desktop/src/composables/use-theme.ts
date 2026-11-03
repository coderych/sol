import { ref } from "vue";
import type { ThemeMode } from "@sol/core";

const mode = ref<ThemeMode>("system");
const dark = ref(false);
const media =
  typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;

function effectiveDark(): boolean {
  return mode.value === "dark" || (mode.value === "system" && media?.matches === true);
}

function apply(): void {
  if (typeof document === "undefined") {
    return;
  }
  dark.value = effectiveDark();
  document.documentElement.classList.toggle("dark", dark.value);
  document.documentElement.style.colorScheme = dark.value ? "dark" : "light";
}

if (media) {
  media.addEventListener("change", () => {
    if (mode.value === "system") {
      apply();
    }
  });
}

export function setThemeMode(next: ThemeMode): void {
  mode.value = next;
  apply();
}

export function useTheme() {
  return { mode, dark, setThemeMode, apply };
}
