import { sol, type JsonValue } from "@sol/sdk";

export interface CustomTab {
  id: string;
  name: string;
  itemIds: string[];
}

export async function loadCustomTabItems<T extends { id: string; createdAt: number }>(
  tab: CustomTab,
  get: (id: string) => Promise<T | null>,
): Promise<{ items: T[]; missingIds: string[] }> {
  const items: T[] = [];
  const missingIds: string[] = [];
  for (let offset = 0; offset < tab.itemIds.length; offset += 20) {
    const ids = tab.itemIds.slice(offset, offset + 20);
    const records = await Promise.all(ids.map(get));
    records.forEach((record, index) => {
      if (record) items.push(record);
      else missingIds.push(ids[index]!);
    });
  }
  items.sort((a, b) => b.createdAt - a.createdAt || b.id.localeCompare(a.id));
  return { items, missingIds };
}

const STORAGE_KEY = "clipboard:custom-tabs";

export async function loadCustomTabs(): Promise<CustomTab[]> {
  try {
    const parsed = await sol.storage.get(STORAGE_KEY);
    return Array.isArray(parsed) ? (parsed as unknown as CustomTab[]) : [];
  } catch {
    return [];
  }
}

export async function saveCustomTabs(tabs: CustomTab[]): Promise<void> {
  await sol.storage.set(STORAGE_KEY, tabs as unknown as JsonValue);
}

export function createCustomTab(
  tabs: CustomTab[],
  rawName: string,
): { tabs: CustomTab[]; created: CustomTab | null } {
  const name = rawName.trim();
  if (!name) return { tabs, created: null };
  const id = `tab-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  const created: CustomTab = { id, name, itemIds: [] };
  return { tabs: [...tabs, created], created };
}

export function renameCustomTab(tabs: CustomTab[], tabId: string, rawName: string): CustomTab[] {
  const name = rawName.trim();
  if (!name) return tabs;
  return tabs.map((tab) => (tab.id === tabId ? { ...tab, name } : tab));
}

export function deleteCustomTab(tabs: CustomTab[], tabId: string): CustomTab[] {
  return tabs.filter((tab) => tab.id !== tabId);
}

export function addItemToCustomTab(tabs: CustomTab[], tabId: string, itemId: string): CustomTab[] {
  if (!itemId) return tabs;
  return tabs.map((tab) => {
    if (tab.id !== tabId) return tab;
    if (tab.itemIds.includes(itemId)) return tab;
    return { ...tab, itemIds: [itemId, ...tab.itemIds] };
  });
}

export function removeItemFromCustomTab(
  tabs: CustomTab[],
  tabId: string,
  itemId: string,
): CustomTab[] {
  return tabs.map((tab) =>
    tab.id === tabId ? { ...tab, itemIds: tab.itemIds.filter((id) => id !== itemId) } : tab,
  );
}
