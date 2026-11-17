import { defineConfig, lazyPlugins } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwind from "@tailwindcss/vite";
export default defineConfig({
  base: "./",
  plugins: lazyPlugins(() => [vue(), tailwind()]),
  run: {
    tasks: {
      build: {
        command: "vp build && vp pack",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
  build: { rolldownOptions: { input: { view: "index.html", settings: "settings.html" } } },
  pack: {
    entry: "src/commands/actions.ts",
    format: ["iife"],
    globalName: "SolTestToolbox",
    dts: false,
    clean: false,
    sourcemap: false,
    deps: { alwaysBundle: ["@sol/sdk"] },
    outputOptions: { entryFileNames: "actions.js" },
  },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
});
