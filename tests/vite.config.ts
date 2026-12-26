import { defineConfig } from "vite-plus";

export default defineConfig({
  run: {
    tasks: {
      "test:e2e": { command: "playwright test", cache: false },
      "test:e2e:ui": { command: "playwright test --ui", cache: false },
      "native:prepare": {
        command: [
          "vp -C fixtures/test-toolbox run --no-cache build",
          "vp -C .. run plugin:package",
          "vp -C ../apps/desktop run --no-cache build-only",
          "cargo build --manifest-path ../apps/desktop/src-tauri/Cargo.toml --profile e2e --features tauri/custom-protocol",
        ],
        cache: false,
      },
      "test:e2e:native": {
        command: ["vp run native:prepare", "playwright test --config playwright.native.config.ts"],
        cache: false,
      },
      "test:e2e:native:smoke": {
        command: [
          "vp run native:prepare",
          "playwright test --config playwright.native.config.ts e2e/native/navigation.spec.ts e2e/native/config-journal.spec.ts e2e/native/logging.spec.ts",
        ],
        cache: false,
      },
      "test:e2e:all": { command: ["vp run test:e2e", "vp run test:e2e:native"], cache: false },
    },
  },
});
