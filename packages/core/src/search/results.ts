import type {
  AppEntry,
  AppSearchHit,
  CommandCandidate,
  CommandDescriptor,
  FileSearchHit,
  InputCapsule,
  ResultSection,
  SearchResult,
  UsageRecord,
} from "../contracts";
import { normalizeQuery } from "./normalize";
import { matchCommands } from "./commands";
import { searchApps } from "./apps";

export interface ColumnarSearchInput {
  query: string;
  apps: readonly AppEntry[];
  files: readonly FileSearchHit[];
  commands: readonly CommandDescriptor[];
  usage: readonly UsageRecord[];
  capsule: InputCapsule | null;
  /** 内容规则等宿主已判定的候选；不重复执行匹配。 */
  extraCommands?: readonly CommandCandidate[];
  limit: number;
  now?: number;
  requestId?: number;
}

export interface SearchGroup {
  id: ResultSection;
  results: SearchResult[];
}

export interface ColumnarSearchOutcome {
  requestId: number;
  results: SearchResult[];
  groups: SearchGroup[];
  recentOnly: boolean;
  truncated: boolean;
}

const SECTION_ORDER: readonly ResultSection[] = ["recent", "apps", "files", "commands"];
const USAGE_WINDOW_MS = 30 * 24 * 60 * 60 * 1000;

export function appResultKey(target: string, args = ""): string {
  return `app:${target.toLocaleLowerCase()}\u0000${args}`;
}

export function fileResultKey(path: string, isDirectory = false): string {
  return `${isDirectory ? "dir" : "file"}:${path.toLocaleLowerCase()}`;
}

export function commandResultKey(id: string): string {
  return `command:${id}`;
}

function usageFor(usage: readonly UsageRecord[], key: string): UsageRecord | undefined {
  return usage.find((record) => record.key === key);
}

/** 使用次数与最近使用只做温和加权，不覆盖文本相关度。 */
export function usageBoost(record: UsageRecord | undefined, now: number): number {
  if (!record) {
    return 0;
  }
  const countBoost = Math.min(120, Math.log2(1 + record.useCount) * 30);
  const age = Math.max(0, now - record.lastUsedAt);
  const recency = age >= USAGE_WINDOW_MS ? 0 : 80 * (1 - age / USAGE_WINDOW_MS);
  return countBoost + recency;
}

function appToResult(hit: AppSearchHit, usage: readonly UsageRecord[], now: number): SearchResult {
  const record = usageFor(usage, appResultKey(hit.app.target, hit.app.args));
  return {
    id: appResultKey(hit.app.target, hit.app.args),
    kind: "app",
    title: hit.app.name,
    subtitle: hit.app.source === "host" ? null : hit.app.target,
    target: hit.app.target,
    section: "apps",
    score: hit.score + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: hit.app.id,
    commandId: null,
    pluginId: null,
  };
}

function fileToResult(
  hit: FileSearchHit,
  usage: readonly UsageRecord[],
  now: number,
  query: string,
): SearchResult {
  const kind = hit.isDirectory ? "directory" : "file";
  const key = fileResultKey(hit.path, hit.isDirectory);
  const record = usageFor(usage, key);
  return {
    id: key,
    kind,
    title: hit.name,
    subtitle: hit.parent,
    target: hit.path,
    section: "files",
    score: fileMatchScore(hit.name, query) + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: null,
    commandId: null,
    pluginId: null,
  };
}

function fileMatchScore(name: string, query: string): number {
  const title = normalizeQuery(name);
  const stem = title.replace(/\.[^.]+$/, "");
  if (title === query || stem === query) return 1000;
  if (title.startsWith(query)) return 900 - Math.min(120, title.length);
  if (title.split(/[\s._-]+/).includes(query)) return 820;
  if (title.includes(query)) return 720;
  return 300;
}

/** 最佳匹配保留所有高相关度且接近首项的结果，不从来源分组移除。 */
export function bestMatches(results: readonly SearchResult[]): SearchResult[] {
  const ranked = rankResults(results);
  const threshold = Math.max(700, (ranked[0]?.score ?? 0) - 160);
  return ranked.filter((result) => result.score >= threshold);
}

function commandToResult(
  candidate: CommandCandidate,
  usage: readonly UsageRecord[],
  now: number,
): SearchResult {
  const key = commandResultKey(candidate.command.id);
  const record = usageFor(usage, key);
  return {
    id: key,
    kind: "command",
    title: candidate.command.name,
    subtitle: null,
    target: candidate.command.id,
    section: "commands",
    score: candidate.score + usageBoost(record, now),
    useCount: record?.useCount ?? 0,
    lastUsedAt: record?.lastUsedAt ?? null,
    appId: null,
    commandId: candidate.command.id,
    pluginId: candidate.command.pluginId ?? null,
    iconUrl: candidate.command.iconUrl ?? null,
  };
}

/** 插件命令 ID 形如 `<pluginId>:<code>`，宿主命令使用 `sol:` 前缀。 */
export function pluginIdFromCommandId(commandId: string | null): string | null {
  if (!commandId || commandId.startsWith("sol:")) {
    return null;
  }
  const separator = commandId.indexOf(":");
  return separator > 0 ? commandId.slice(0, separator) : null;
}

/**
 * 使用记录只保存目标路径；重新索引后必须用当前 app id 执行，
 * 否则最近使用会拿路径当 id 调用 apps_launch。
 */
function recentResult(record: UsageRecord, apps: readonly AppEntry[]): SearchResult {
  const isApp = record.key.startsWith("app:");
  const isCommand = record.key.startsWith("command:");
  const app = isApp
    ? apps.find(
        (entry) =>
          appResultKey(entry.target, entry.args).toLocaleLowerCase() ===
            record.key.toLocaleLowerCase() ||
          entry.target.toLocaleLowerCase() === record.target.toLocaleLowerCase(),
      )
    : undefined;
  return {
    id: record.key,
    kind: record.kind,
    title: app?.name ?? record.title,
    subtitle: isCommand ? null : (app?.target ?? record.target),
    target: app?.target ?? record.target,
    section: "recent",
    score: record.useCount * 10 + record.lastUsedAt / 1e10,
    useCount: record.useCount,
    lastUsedAt: record.lastUsedAt,
    appId: app?.id ?? null,
    commandId: isCommand ? record.target : null,
    pluginId: isCommand ? pluginIdFromCommandId(record.target) : null,
  };
}

function compareResults(left: SearchResult, right: SearchResult): number {
  if (right.score !== left.score) {
    return right.score - left.score;
  }
  const section = SECTION_ORDER.indexOf(left.section) - SECTION_ORDER.indexOf(right.section);
  if (section !== 0) {
    return section;
  }
  return left.title.localeCompare(right.title, "zh-Hans-CN");
}

function dedupe(results: readonly SearchResult[]): SearchResult[] {
  const best = new Map<string, SearchResult>();
  for (const result of results) {
    const existing = best.get(result.id);
    if (!existing || result.score > existing.score) {
      best.set(result.id, result);
    }
  }
  return [...best.values()];
}

/** 相关度、使用次数和最近使用共同排序；同一目标只保留最高分。 */
export function rankResults(results: readonly SearchResult[]): SearchResult[] {
  return dedupe(results).sort(compareResults);
}

/** 聚合模式按固定顺序分组，空组不出现。 */
export function groupResults(results: readonly SearchResult[]): SearchGroup[] {
  const groups: SearchGroup[] = [];
  for (const id of SECTION_ORDER) {
    const matched = results.filter((result) => result.section === id);
    if (matched.length > 0) {
      groups.push({ id, results: matched });
    }
  }
  return groups;
}

function recentResults(
  usage: readonly UsageRecord[],
  limit: number,
  apps: readonly AppEntry[],
): SearchResult[] {
  return [...usage]
    .sort((left, right) => right.lastUsedAt - left.lastUsedAt)
    .slice(0, limit)
    .map((record) => recentResult(record, apps));
}

/**
 * 空查询只返回使用记录；有关键词时聚合应用、文件与命令，
 * 并允许使用记录提升同目标排序。搜索阶段不调用任何副作用。
 */
export function searchColumnar(input: ColumnarSearchInput): ColumnarSearchOutcome {
  const requestId = input.requestId ?? 0;
  const query = normalizeQuery(input.query);
  const now = input.now ?? Date.now();

  if (query.length === 0 && !input.capsule?.items.length) {
    const results = recentResults(input.usage, input.limit, input.apps);
    return {
      requestId,
      results,
      groups: groupResults(results),
      recentOnly: true,
      truncated: input.usage.length > input.limit,
    };
  }

  const appHits =
    query.length === 0
      ? { hits: [], truncated: false }
      : searchApps(input.apps, input.query, {
          requestId,
          limit: input.limit * 2,
        });
  const commandCandidates = [
    ...(query.length > 0 ? matchCommands(input.commands, input.query, input.capsule) : []),
    ...(input.extraCommands ?? []),
  ];
  const results = rankResults([
    ...appHits.hits.map((hit) => appToResult(hit, input.usage, now)),
    ...input.files.map((hit) => fileToResult(hit, input.usage, now, query)),
    ...commandCandidates.map((candidate) => commandToResult(candidate, input.usage, now)),
  ]).slice(0, input.limit);

  return {
    requestId,
    results,
    groups: groupResults(results),
    recentOnly: false,
    truncated: appHits.truncated || results.length === input.limit,
  };
}

/** 裸数字、IP 和纯路径片段保持原输入；只有声明过的补全才被 Tab 采用。 */
export function resolveTabCompletion(
  rawQuery: string,
  candidates: readonly string[],
): string | null {
  const query = rawQuery.trim();
  if (query.length === 0) {
    return null;
  }
  if (/^\d+(\.\d+)*$/.test(query) || /^[\d.:/\\]+$/.test(query)) {
    return null;
  }
  const normalized = normalizeQuery(query);
  const matches = [
    ...new Set(
      candidates
        .map((candidate) => candidate.trim())
        .filter((candidate) => candidate.length > 0)
        .filter((candidate) => normalizeQuery(candidate).startsWith(normalized)),
    ),
  ];
  return matches.length === 1 ? matches[0]! : null;
}
