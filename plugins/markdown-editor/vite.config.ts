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
  build: {
    rolldownOptions: {
      input: { view: "index.html" },
      output: {
        codeSplitting: {
          groups: [
            {
              name: "milkdown",
              test: /node_modules[\\/]@milkdown/,
            },
            {
              name: "prosemirror",
              test: /node_modules[\\/]prosemirror-/,
            },
            {
              name: "markdown-parser",
              test: /node_modules[\\/](markdown-it|remark-|unified|mdast-|micromark|unist-|hast-)/,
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
