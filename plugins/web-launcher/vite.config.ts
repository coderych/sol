import { defineConfig } from "vite-plus";
export default defineConfig({
  run: {
    tasks: {
      build: {
        command: "vp pack",
        dependsOn: ["@sol/sdk#build"],
      },
    },
  },
  pack: {
    entry: "src/commands/actions.ts",
    format: ["iife"],
    globalName: "SolWebLauncher",
    dts: false,
    clean: false,
    sourcemap: false,
    deps: { alwaysBundle: ["@sol/sdk"] },
    outputOptions: { entryFileNames: "actions.js" },
  },
  test: { include: ["src/**/__tests__/**/*.test.ts"] },
});
