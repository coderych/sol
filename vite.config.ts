import { defineConfig } from "vite-plus";

export default defineConfig({
  staged: {
    "*": "vp check --fix",
  },
  fmt: { ignorePatterns: ["plugins/demo/dist/**", "plugins/demo-script/dist/**"] },
  lint: {
    ignorePatterns: ["plugins/demo/dist/**", "plugins/demo-script/dist/**"],
    jsPlugins: [{ name: "vite-plus", specifier: "vite-plus/oxlint-plugin" }],
    rules: { "vite-plus/prefer-vite-plus-imports": "error" },
    options: { typeAware: true, typeCheck: true },
  },
  run: {
    cache: true,
  },
  test: {
    projects: [
      "apps/desktop/vite.config.ts",
      "packages/core/vite.config.ts",
      "packages/sdk/vite.config.ts",
    ],
  },
});
