import path from "node:path";
import { defineConfig, lazyPlugins } from "vite-plus";
import vue from "@vitejs/plugin-vue";
import tailwind from "@tailwindcss/vite";

const normalizeWatchPath = (filePath: string) => {
  const normalized = filePath.replace(/\\/g, "/");
  return process.platform === "win32" ? normalized.toLowerCase() : normalized;
};

const pluginRoot = normalizeWatchPath(path.resolve(import.meta.dirname));
const watchedRootFiles = new Set(
  ["index.html", "package.json", "sol.plugin.json", "vite.config.ts", "tsconfig.json"].map(
    (name) => `${pluginRoot}/${name}`,
  ),
);

export default defineConfig({
  base: "./",
  plugins: lazyPlugins(() => [vue(), tailwind()]),
  server: {
    watch: {
      // 开发态下在插件目录内保存任意测试文件（及宿主原子写临时文件 `.sol-write*`）时，
      // 忽略非源码文件，避免 Vite / Tailwind 触发整页刷新或闪烁。
      ignored: (filePath: string) => {
        const normalized = normalizeWatchPath(filePath);
        if (normalized.includes("/.sol-write")) return true;
        if (!normalized.startsWith(`${pluginRoot}/`)) return false;
        if (normalized === `${pluginRoot}/src` || normalized.startsWith(`${pluginRoot}/src/`)) {
          return false;
        }
        if (
          normalized === `${pluginRoot}/public` ||
          normalized.startsWith(`${pluginRoot}/public/`)
        ) {
          return false;
        }
        if (watchedRootFiles.has(normalized)) return false;
        return true;
      },
    },
  },
  run: {
    tasks: {
      build: {
        command: "vp build",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
  build: {
    rolldownOptions: {
      input: { view: "index.html" },
      output: {
        codeSplitting: {
          groups: [
            {
              name: "codemirror-core",
              test: /node_modules[\\/](@codemirror[\\/](state|view|commands|language|search|autocomplete)|@lezer[\\/](common|highlight|lr))/,
            },
            {
              name: "vendor",
              test: /node_modules[\\/](vue|@vue|@phosphor-icons)/,
            },
          ],
        },
      },
    },
  },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
});
