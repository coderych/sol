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
  optimizeDeps: { entries: ["index.html"] },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
  run: {
    tasks: {
      build: {
        command: "vp build && node scripts/bundle-templates.mjs",
        dependsOn: ["@sol/sdk#build"],
        cache: false,
      },
    },
  },
});
