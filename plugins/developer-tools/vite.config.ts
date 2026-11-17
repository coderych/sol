import { defineConfig, lazyPlugins } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwind from "@tailwindcss/vite";

export default defineConfig({
  base: "./",
  plugins: lazyPlugins(() => [vue(), tailwind()]),
  run: {
    tasks: {
      build: {
        command: "vp build && node scripts/bundle-template-deps.mjs",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
});
