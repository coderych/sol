import { expect, type Page } from "@playwright/test";

export const searchInput = (page: Page) =>
  page.getByRole("combobox", { name: "搜索应用", exact: true });
export const searchResults = (page: Page) => page.getByRole("listbox", { name: "搜索结果" });

export async function openSettings(page: Page): Promise<void> {
  await page.getByRole("button", { name: "打开设置", exact: true }).click();
  await expect(page.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
}

// 现有设置控件没有关联 label，按可见字段名找到包含控件的行。
export function settingRow(page: Page, label: string) {
  return page
    .getByText(label, { exact: true })
    .locator("xpath=ancestor::div[contains(@class, 'justify-between')][1]");
}

export async function selectSetting(page: Page, label: string, value: string): Promise<void> {
  await settingRow(page, label).getByRole("combobox").click();
  await page.getByRole("option", { name: value, exact: true }).click();
}
