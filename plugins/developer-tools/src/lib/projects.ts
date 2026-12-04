import type { PluginProjectInfo } from "@sol/sdk";

export const PROJECTS_KEY = "projects";
export const LAST_ROOT_KEY = "lastProject";
export const DEFAULT_DEV_URL = "http://localhost:5173";

export interface ProjectRecord {
  root: string;
  devUrl: string;
  name: string;
  id: string;
  iconUrl: string;
  addedAt: number;
  info: PluginProjectInfo | null;
  error: string | null;
}

export type StoredProject = Pick<ProjectRecord, "root" | "devUrl" | "name" | "id" | "addedAt">;

export function storedProjects(records: ProjectRecord[]): StoredProject[] {
  return records.map(({ root, devUrl, name, id, addedAt }) => ({
    root,
    devUrl,
    name,
    id,
    addedAt,
  }));
}

export function normalizeProjects(value: unknown): ProjectRecord[] {
  if (!Array.isArray(value)) return [];
  const records: ProjectRecord[] = [];
  const seen = new Set<string>();
  for (const item of value) {
    if (!item || typeof item !== "object") continue;
    const raw = item as Record<string, unknown>;
    if (typeof raw.root !== "string" || !raw.root || seen.has(raw.root)) continue;
    const name = typeof raw.name === "string" && raw.name ? raw.name : raw.root;
    const id = typeof raw.id === "string" ? raw.id : "";
    const iconUrl = "";
    const devUrl = typeof raw.devUrl === "string" ? raw.devUrl : DEFAULT_DEV_URL;
    const addedAt = typeof raw.addedAt === "number" ? raw.addedAt : Date.now();
    seen.add(raw.root);
    records.push({ root: raw.root, name, id, iconUrl, devUrl, addedAt, info: null, error: null });
  }
  return records;
}
