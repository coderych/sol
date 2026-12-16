import { defineConfig } from "vite-plus";

export default defineConfig({
  staged: {
    "*": "vp check --fix",
  },
  fmt: {},
  lint: {
    jsPlugins: [{ name: "vite-plus", specifier: "vite-plus/oxlint-plugin" }],
    rules: { "vite-plus/prefer-vite-plus-imports": "error" },
    options: { typeAware: true, typeCheck: true },
    ignorePatterns: ["plugins/developer-tools/templates/**", "plugins/dev-templates.json"],
  },
  run: {
    cache: true,
    tasks: {
      "dev:desktop": {
        command: "vp -C apps/desktop exec tauri dev",
        cache: false,
      },
      "test:e2e": { command: "vp -C tests run test:e2e", cache: false },
      "test:e2e:native": { command: "vp -C tests run test:e2e:native", cache: false },
      "test:e2e:all": { command: "vp -C tests run test:e2e:all", cache: false },
    },
  },
  test: {
    projects: [
      "apps/desktop/vite.config.ts",
      "packages/core/vite.config.ts",
      "packages/sdk/vite.config.ts",
      "plugins/*/vite.config.ts",
    ],
  },
});
