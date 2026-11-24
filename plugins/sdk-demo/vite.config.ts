import { readFileSync } from "node:fs";
import { defineConfig, lazyPlugins } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwind from "@tailwindcss/vite";

const version = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8"))
  .version as string;

export default defineConfig({
  base: "./",
  define: { __PLUGIN_VERSION__: JSON.stringify(version) },
  plugins: lazyPlugins(() => [vue(), tailwind()]),
  run: {
    tasks: {
      build: {
        command: "vp build && vp pack && node scripts/package.mjs",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
  build: {
    rolldownOptions: {
      input: { view: "index.html", settings: "settings.html", windows: "windows.html" },
    },
  },
  pack: {
    entry: "src/actions.ts",
    format: ["iife"],
    globalName: "SolSdkDemo",
    dts: false,
    clean: false,
    sourcemap: false,
    deps: { alwaysBundle: ["@sol/sdk"] },
    outputOptions: { entryFileNames: "actions.js" },
  },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
});
