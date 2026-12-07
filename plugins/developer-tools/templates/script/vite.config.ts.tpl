import { defineConfig } from "vite-plus";

export default defineConfig({
  pack: {
    entry: "src/commands/__ENTRY__",
    format: ["iife"],
    globalName: "SolPlugin",
    dts: false,
    sourcemap: false,
    deps: { alwaysBundle: ["@sol/sdk"] },
    outputOptions: { entryFileNames: "actions.js" },
  },
});
