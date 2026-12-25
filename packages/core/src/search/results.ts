import type {
  InputCapsule,
  ResultSection,
  SearchProvider,
  SearchRequest,
  SearchResult,
} from "../contracts";
import { isPluginCommandId } from "../schemas";
import { isLiteralQuery, normalizeQuery } from "./normalize";
import { createLocalSearchProviders, type LocalSearchSnapshot } from "./providers";
export { appResultKey, fileResultKey, commandResultKey, usageBoost } from "./projection";

/** 本地同步查询；时间与索引均由调用方提供。 */
export interface ColumnarSearchInput extends LocalSearchSnapshot {
  query: string;
  capsule: InputCapsule | null;
  limit: number;
  requestId?: number;
  signal?: AbortSignal;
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
  cancelled: boolean;
}

const SECTION_ORDER: readonly ResultSection[] = ["recent", "apps", "files", "commands"];

/** 最佳匹配保留所有高相关度且接近首项的结果，不从来源分组移除。 */
export function bestMatches(results: readonly SearchResult[]): SearchResult[] {
  const ranked = rankResults(results);
  let maxBaseScore = 0;
  for (const result of ranked) {
    if (result.baseScore > maxBaseScore) maxBaseScore = result.baseScore;
  }
  const threshold = Math.max(700, maxBaseScore - 160);
  return ranked.filter((result) => result.baseScore >= threshold);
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

function sourceRank(result: SearchResult): number {
  if (result.kind === "app") return 0;
  if (result.kind === "file") return 1;
  if (result.kind === "directory") return 2;
  return result.commandId && isPluginCommandId(result.commandId) ? 4 : 3;
}
const titleCollator = new Intl.Collator("zh-CN");
function compareResults(left: SearchResult, right: SearchResult): number {
  return (
    matchTier(right.baseScore) - matchTier(left.baseScore) ||
    right.score - left.score ||
    sourceRank(left) - sourceRank(right) ||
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

/** 各来源只产出候选，统一去重、加权排序并隔离取消结果。 */
export function searchProviders(
  request: SearchRequest,
  providers: readonly SearchProvider[],
  limit: number,
): ColumnarSearchOutcome {
  const empty = normalizeQuery(request.query).length === 0;
  const recentOnly = empty && !request.input?.items.length;
  const cancelled = (): ColumnarSearchOutcome => ({
    requestId: request.requestId,
    results: [],
    groups: [],
    recentOnly,
    truncated: false,
    cancelled: true,
  });
  if (request.signal.aborted) return cancelled();
  function* candidates(): Generator<SearchResult> {
    for (const provider of providers) {
      if (request.signal.aborted) return;
      if (provider.id === "recent") continue;
      for (const result of provider.search(request)) {
        if (request.signal.aborted) return;
        yield result;
      }
    }
  }
  const ranked = rankResults(candidates(), limit + 1);
  if (request.signal.aborted) return cancelled();
  const recent = recentOnly
    ? providers
        .filter((provider) => provider.id === "recent")
        .flatMap((provider) => [...provider.search(request)])
    : [];
  if (request.signal.aborted) return cancelled();
  const combined = [
    ...ranked,
    ...recent.filter((result) => !ranked.some((candidate) => candidate.id === result.id)),
  ];
  const results = combined.slice(0, limit);
  return {
    requestId: request.requestId,
    results,
    groups: groupResults(results),
    recentOnly,
    truncated: combined.length > limit,
    cancelled: false,
  };
}

/** 快照查询使用同一 Provider 管线，不访问磁盘、IPC 或系统时钟。 */
export function searchColumnar(input: ColumnarSearchInput): ColumnarSearchOutcome {
  return searchProviders(
    {
      query: input.query,
      input: input.capsule,
      requestId: input.requestId ?? 0,
      signal: input.signal ?? new AbortController().signal,
    },
    createLocalSearchProviders(input),
    input.limit,
  );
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
