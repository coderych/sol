import type { AppEntry, AppSearchHit } from "../contracts";
import { matchPrepared, prepareApp, prepareQuery } from "./matching";

export interface AppSearchOutcome {
  requestId: number;
  hits: AppSearchHit[];
  truncated: boolean;
}

export interface AppSearchOptions {
  requestId?: number;
  limit?: number;
  budgetMs?: number;
  locale?: string;
  now?: () => number;
  isAborted?: () => boolean;
}

/** 返回该应用的最佳字段匹配。 */
export function matchApplication(app: AppEntry, rawQuery: string): AppSearchHit | null {
  const match = matchPrepared(prepareApp(app), prepareQuery(rawQuery));
  return match ? { app, ...match } : null;
}

const collators = new Map<string, Intl.Collator>();
function getCollator(locale = "zh-CN"): Intl.Collator {
  let collator = collators.get(locale);
  if (!collator) {
    collator = new Intl.Collator(locale);
    collators.set(locale, collator);
  }
  return collator;
}

function compareHits(left: AppSearchHit, right: AppSearchHit, collator: Intl.Collator): number {
  if (right.score !== left.score) {
    return right.score - left.score;
  }
  return collator.compare(left.app.name, right.app.name) || left.app.id.localeCompare(right.app.id);
}

function dedupeKey(app: AppEntry): string {
  return `${app.target.toLocaleLowerCase()}\u0000${app.args}`;
}

/**
 * 在应用索引内检索并去重。每 32 项检查一次预算与取消信号，
 * 超预算时返回已收集结果并将 truncated 置为 true。
 */
export function searchApps(
  apps: readonly AppEntry[],
  rawQuery: string,
  options: AppSearchOptions = {},
): AppSearchOutcome {
  const requestId = options.requestId ?? 0;
  const limit = options.limit ?? 50;
  const budgetMs = options.budgetMs ?? Infinity;
  const now = options.now ?? Date.now;
  const collator = getCollator(options.locale);
  const deadline = now() + budgetMs;
  const bestByTarget = new Map<string, AppSearchHit>();
  let truncated = false;
  const query = prepareQuery(rawQuery);

  for (let index = 0; index < apps.length; index += 1) {
    if ((index & 31) === 0 && (options.isAborted?.() === true || now() > deadline)) {
      truncated = true;
      break;
    }
    const app = apps[index];
    if (app === undefined) {
      continue;
    }
    const match = matchPrepared(prepareApp(app), query);
    const hit = match ? { app, ...match } : null;
    if (hit === null) {
      continue;
    }
    const key = dedupeKey(hit.app);
    const existing = bestByTarget.get(key);
    if (existing === undefined || compareHits(hit, existing, collator) < 0) {
      bestByTarget.set(key, hit);
    }
  }

  const hits = [...bestByTarget.values()]
    .sort((left, right) => compareHits(left, right, collator))
    .slice(0, limit);
  return { requestId, hits, truncated };
}
