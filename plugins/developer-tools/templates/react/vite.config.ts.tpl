import { defineConfig, lazyPlugins } from "vite-plus";
import react from "@vitejs/plugin-react";

export default defineConfig({
  base: "./",
  plugins: lazyPlugins(() => [react()]),
  __PACK__,
});
