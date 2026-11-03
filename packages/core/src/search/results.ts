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
import {
  matchPrepared,
  prepareApp,
  prepareFile,
  prepareQuery,
  type PreparedQuery,
} from "./matching";
import { isLiteralQuery, normalizeQuery } from "./normalize";
import { matchCommands } from "./commands";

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
  showRecent?: boolean;
  showHostCommands?: boolean;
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

function appToResult(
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

function fileToResult(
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

/** 最佳匹配保留所有高相关度且接近首项的结果，不从来源分组移除。 */
export function bestMatches(results: readonly SearchResult[]): SearchResult[] {
  const ranked = rankResults(results);
  const threshold = Math.max(700, Math.max(0, ...ranked.map((result) => result.baseScore)) - 160);
  return ranked.filter((result) => result.baseScore >= threshold);
}

function commandToResult(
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
    ? (apps.find(
        (entry) =>
          appResultKey(entry.target, entry.args).toLowerCase() === record.key.toLowerCase(),
      ) ??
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
  };
}

export function matchTier(score: number): number {
  return score >= 950
    ? 5
    : score >= 850
      ? 4
      : score >= 750
        ? 3
        : score >= 650
          ? 2
          : score >= 450
            ? 1
            : 0;
}

const sourceRank = { app: 0, file: 1, directory: 2, command: 3 };
const titleCollator = new Intl.Collator("zh-CN");
function compareResults(left: SearchResult, right: SearchResult): number {
  return (
    matchTier(right.baseScore) - matchTier(left.baseScore) ||
    right.score - left.score ||
    sourceRank[left.kind] - sourceRank[right.kind] ||
    titleCollator.compare(left.title, right.title) ||
    left.id.localeCompare(right.id)
  );
}

function dedupe(results: Iterable<SearchResult>): SearchResult[] {
  const best = new Map<string, SearchResult>();
  for (const result of results) {
    const existing = best.get(result.id);
    if (!existing || compareResults(result, existing) < 0) {
      best.set(result.id, result);
    }
  }
  return [...best.values()];
}

/** 相关度、使用次数和最近使用共同排序；同一目标只保留最高分。 */
export function rankResults(results: Iterable<SearchResult>, limit = Infinity): SearchResult[] {
  if (!Number.isFinite(limit)) return dedupe(results).sort(compareResults);
  if (limit <= 0) return [];
  // 每个候选仍参与评分；被淘汰的实体不可能让后续更弱副本进入前 N 项。
  const ranked: SearchResult[] = [];
  const included = new Map<string, SearchResult>();
  for (const result of results) {
    if (ranked.length === limit && compareResults(result, ranked[limit - 1]!) >= 0) continue;
    const existing = included.get(result.id);
    if (existing) {
      if (compareResults(result, existing) >= 0) continue;
      ranked.splice(ranked.indexOf(existing), 1);
    }
    let low = 0;
    let high = ranked.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      if (compareResults(result, ranked[middle]!) < 0) high = middle;
      else low = middle + 1;
    }
    ranked.splice(low, 0, result);
    included.set(result.id, result);
    if (ranked.length > limit) included.delete(ranked.pop()!.id);
  }
  return ranked;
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

/**
 * 空查询只返回使用记录；有关键词时聚合应用、文件与命令，
 * 并允许使用记录提升同目标排序。搜索阶段不调用任何副作用。
 */
export function searchColumnar(input: ColumnarSearchInput): ColumnarSearchOutcome {
  const requestId = input.requestId ?? 0;
  const query = normalizeQuery(input.query);
  const preparedQuery = prepareQuery(input.query);
  const now = input.now ?? Date.now();
  const usage = new Map(input.usage.map((record) => [record.key, record]));
  const recentUsage =
    input.showRecent === false
      ? []
      : input.usage.filter(
          (record) => input.showHostCommands !== false || record.kind !== "command",
        );

  if (query.length === 0 && !input.capsule?.items.length) {
    const results = recentResults(recentUsage, input.limit, input.apps, input.commands);
    return {
      requestId,
      results,
      groups: groupResults(results),
      recentOnly: true,
      truncated: recentUsage.length > input.limit,
    };
  }

  const commandCandidates = [
    ...(query.length > 0
      ? matchCommands(
          input.showHostCommands === false ? [] : input.commands,
          input.query,
          input.capsule,
        )
      : []),
    ...(input.showHostCommands === false ? [] : (input.extraCommands ?? [])),
  ];
  function* scoredResults(): Generator<SearchResult> {
    if (query.length > 0) {
      for (const app of input.apps) {
        const match = matchPrepared(prepareApp(app), preparedQuery);
        if (match) yield appToResult({ app, ...match }, usage, now);
      }
    }
    for (const file of input.files) {
      const result = fileToResult(file, usage, now, preparedQuery);
      if (result) yield result;
    }
    for (const candidate of commandCandidates) yield commandToResult(candidate, usage, now);
  }
  const ranked = rankResults(scoredResults(), input.limit + 1);
  const combined =
    query.length === 0
      ? [
          ...ranked,
          ...recentResults(recentUsage, input.limit, input.apps, input.commands).filter(
            (result) => !ranked.some((candidate) => candidate.id === result.id),
          ),
        ]
      : ranked;
  const results = combined.slice(0, input.limit);

  return {
    requestId,
    results,
    groups: groupResults(results),
    recentOnly: false,
    truncated: combined.length > input.limit,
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
  if (isLiteralQuery(query) || /^[\d.:/\\]+$/.test(query)) {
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
