import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e/native",
  fullyParallel: false,
  workers: 1,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 2 : 0,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  outputDir: "test-results/native",
  reporter: [["list"], ["html", { outputFolder: "playwright-report/native", open: "never" }]],
});
