import { expect, test } from "@playwright/test";

test("截图选区外遮罩不会被共享样式禁用", async ({ page }) => {
  await page.addInitScript(() => {
    const display = {
      id: "display",
      kind: "display",
      name: "Display",
      bounds: { x: 0, y: 0, width: 800, height: 600 },
      scaleFactor: 1,
    };
    Object.assign(window, {
      __TAURI_INTERNALS__: { invoke: async () => {} },
      __SOL_CAPTURE_PICKER__: {
        mode: "region",
        display,
        english: false,
        sources: [display],
      },
    });
  });
  await page.goto("/capture.html");
  await page.getByRole("main", { name: "选择捕获区域" }).press("ArrowRight");
  await expect(page.locator(".capture-outline")).toBeVisible();
  await expect(page.locator(".capture-outline")).not.toHaveCSS("box-shadow", "none");
});
