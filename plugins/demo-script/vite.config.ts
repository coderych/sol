import { defineConfig } from "vite-plus";

export default defineConfig({
  build: {
    lib: {
      entry: "src/index.ts",
      formats: ["iife"],
      name: "SolDemoScript",
      fileName: () => "index.js",
    },
    outDir: "dist",
    emptyOutDir: true,
    minify: false,
  },
});
