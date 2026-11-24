import { defineConfig } from "vite-plus";

export default defineConfig({
  run: {
    tasks: {
      "test:e2e": { command: "playwright test", cache: false },
      "test:e2e:ui": { command: "playwright test --ui", cache: false },
      "test:e2e:native": {
        command: [
          "vp -C ../plugins/developer-tools run --no-cache build",
          "vp -C ../plugins/test-toolbox run --no-cache build",
          "vp -C ../plugins/sdk-demo run --no-cache build",
          "vp -C .. run market:package",
          "vp -C ../apps/desktop run --no-cache build-only",
          "cargo build --manifest-path ../apps/desktop/src-tauri/Cargo.toml --profile e2e --features tauri/custom-protocol",
          "playwright test --config playwright.native.config.ts",
        ],
        cache: false,
      },
      "test:e2e:all": { command: ["vp run test:e2e", "vp run test:e2e:native"], cache: false },
    },
  },
});
