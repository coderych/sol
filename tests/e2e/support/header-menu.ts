import type { Page } from "@playwright/test";
import { expect, invoke, type NativeSession } from "./native-host";

export function headerMenus(native: NativeSession): Page[] {
  return native.browser
    .contexts()[0]!
    .pages()
    .filter((page) => page.url().endsWith("/header-menu.html"));
}

export async function headerMenu(native: NativeSession): Promise<Page> {
  await expect.poll(() => headerMenus(native).length).toBe(1);
  const menu = headerMenus(native)[0]!;
  await expect(menu.getByRole("menu", { name: "更多", exact: true })).toBeVisible();
  const label = await menu.evaluate(() => window.__TAURI_INTERNALS__.metadata.currentWindow.label);
  await expect.poll(() => invoke(native.page, "plugin:window|is_visible", { label })).toBe(true);
  return menu;
}

export async function selectHeaderMenu(native: NativeSession, path: string): Promise<void> {
  const menu = await headerMenu(native);
  const labels = path.split(">");
  for (const [index, name] of labels.entries()) {
    await menu.getByRole(index ? "menuitemcheckbox" : "menuitem", { name, exact: true }).click();
  }
  await expect.poll(() => menu.isClosed()).toBe(true);
}
