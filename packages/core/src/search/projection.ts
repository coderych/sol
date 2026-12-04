import type {
  AppEntry,
  AppSearchHit,
  CommandCandidate,
  CommandDescriptor,
  FileSearchHit,
  SearchResult,
  UsageRecord,
} from "../contracts";
import { matchPrepared, prepareFile, type PreparedQuery } from "./matching";

const USAGE_WINDOW_MS = 30 * 24 * 60 * 60 * 1000;

export function appResultKey(target: string, args = ""): string {
  return `app:${target.toLowerCase()}\u0000${args}`;
}

export function fileResultKey(path: string, isDirectory = false): string {
  return `${isDirectory ? "dir" : "file"}:${path.toLowerCase()}`;
}

export function commandResultKey(id: string): string {
  return `command:${id}`;
}

/** 使用次数与最近使用只做温和加权，不覆盖文本相关度。 */
export function usageBoost(record: UsageRecord | undefined, now: number): number {
  if (!record) {
    return 0;
  }
  const countBoost = Math.round(Math.min(120, Math.log2(1 + record.useCount) * 30));
  const age = Math.max(0, now - record.lastUsedAt);
  const recency = age >= USAGE_WINDOW_MS ? 0 : 80 * (1 - age / USAGE_WINDOW_MS);
  return Math.min(200, countBoost + Math.round(recency));
}

export function appToResult(
  hit: AppSearchHit,
  usage: ReadonlyMap<string, UsageRecord>,
  now: number,
): SearchResult {
  const key = appResultKey(hit.app.target, hit.app.args);
  const record = usage.get(key);
  return {
    id: key,
    kind: "app",
    title: hit.app.name,
    subtitle: hit.app.source === "host" ? null : hit.app.target,
    target: hit.app.target,
    section: "apps",
    baseScore: hit.score,
    score: hit.score + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: hit.app.id,
    commandId: null,
    highlight: hit.highlight,
  };
}

export function fileToResult(
  hit: FileSearchHit,
  usage: ReadonlyMap<string, UsageRecord>,
  now: number,
  query: PreparedQuery,
): SearchResult | null {
  const match = matchPrepared(prepareFile(hit), query);
  if (!match) return null;
  const kind = hit.isDirectory ? "directory" : "file";
  const key = fileResultKey(hit.path, hit.isDirectory);
  const record = usage.get(key);
  return {
    id: key,
    kind,
    title: hit.name,
    subtitle: hit.parent,
    target: hit.path,
    section: "files",
    baseScore: match.score,
    score: match.score + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: null,
    commandId: null,
    highlight: match.highlight,
  };
}

export function commandToResult(
  candidate: CommandCandidate,
  usage: ReadonlyMap<string, UsageRecord>,
  now: number,
): SearchResult {
  const key = commandResultKey(candidate.command.id);
  const record = usage.get(key);
  return {
    id: key,
    kind: "command",
    title: candidate.command.name,
    subtitle: null,
    target: candidate.command.id,
    section: "commands",
    baseScore: candidate.score,
    score: candidate.score + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: null,
    commandId: candidate.command.id,
    iconUrl: candidate.command.iconUrl ?? null,
    development: candidate.command.development,
    highlight: candidate.highlight,
  };
}

/**
 * 使用记录只保存目标路径；重新索引后必须用当前 app id 执行，
 * 否则最近使用会拿路径当 id 调用 apps_launch。
 */
function recentResult(
  record: UsageRecord,
  apps: readonly AppEntry[],
  commands: readonly CommandDescriptor[],
): SearchResult {
  const isApp = record.key.startsWith("app:");
  const isCommand = record.key.startsWith("command:");
  const app = isApp
    ? (apps.find((entry) => appResultKey(entry.target, entry.args) === record.key) ??
      (!record.key.includes("\u0000")
        ? apps.find((entry) => entry.target.toLowerCase() === record.target.toLowerCase())
        : undefined))
    : undefined;
  const command = isCommand ? commands.find((entry) => entry.id === record.target) : undefined;
  return {
    id: record.key,
    kind: record.kind,
    title: app?.name ?? command?.name ?? record.title,
    subtitle: isCommand ? null : (app?.target ?? record.target),
    target: app?.target ?? record.target,
    section: "recent",
    baseScore: 0,
    score: 0,
    useCount: record.useCount,
    lastUsedAt: record.lastUsedAt,
    appId: app?.id ?? null,
    commandId: isCommand ? record.target : null,
    iconUrl: command?.iconUrl ?? null,
    development: command?.development,
  };
}

export function recentResults(
  usage: readonly UsageRecord[],
  limit: number,
  apps: readonly AppEntry[],
  commands: readonly CommandDescriptor[],
): SearchResult[] {
  return [...usage]
    .sort(
      (left, right) =>
        right.lastUsedAt - left.lastUsedAt ||
        right.useCount - left.useCount ||
        left.key.localeCompare(right.key),
    )
    .slice(0, limit)
    .map((record) => recentResult(record, apps, commands));
}
