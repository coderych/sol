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
    // Supabase Edge Functions 使用 Deno 运行时与远程导入，由 supabase CLI 校验。
    ignorePatterns: [
      "server/supabase/functions/**",
      "plugins/developer-tools/templates/**",
      "plugins/developer-tools/templates.generated.json",
      "plugins/dev-templates.json",
    ],
  },
  run: {
    cache: true,
    tasks: {
      "dev:desktop": {
        command: ["vp run market:package", "vp -C apps/desktop exec tauri dev"],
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
      "plugins/sdk-demo/vite.config.ts",
      "plugins/ip/vite.config.ts",
      "plugins/clipboard/vite.config.ts",
      "plugins/search/vite.config.ts",
      "plugins/kill/vite.config.ts",
      "plugins/translate/vite.config.ts",
      "plugins/developer-tools/vite.config.ts",
    ],
  },
});
