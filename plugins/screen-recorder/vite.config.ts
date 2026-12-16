import { defineConfig, lazyPlugins } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwind from "@tailwindcss/vite";

export default defineConfig({
  base: "./",
  plugins: lazyPlugins(() => [vue(), tailwind()]),
  run: {
    tasks: {
      build: {
        command: "vp build",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
  build: { rolldownOptions: { input: { view: "index.html" } } },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
});
