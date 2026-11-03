import { pinyin } from "pinyin-pro";
import type { AppEntry, AppMatchKind, AppSearchHit } from "../contracts";
import { normalizeQuery } from "./normalize";

export interface AppSearchOutcome {
  requestId: number;
  hits: AppSearchHit[];
  truncated: boolean;
}

export interface AppSearchOptions {
  requestId?: number;
  limit?: number;
  budgetMs?: number;
  now?: () => number;
  isAborted?: () => boolean;
}

const KIND_RANK: Record<AppMatchKind, number> = {
  exact: 7,
  prefix: 6,
  pinyin: 5,
  word: 4,
  substring: 3,
  target: 2,
  fuzzy: 1,
};

const PINYIN_CACHE = new WeakMap<AppEntry, string>();

function basenameWithoutExtension(target: string): string {
  const file = target.split(/[\\/]/).pop() ?? target;
  return file.replace(/\.[^.]+$/, "").toLocaleLowerCase();
}

function initialsOf(app: AppEntry): string {
  const cached = PINYIN_CACHE.get(app);
  if (cached !== undefined) {
    return cached;
  }
  const parts = pinyin(app.name, {
    pattern: "first",
    toneType: "none",
    type: "array",
    nonZh: "consecutive",
  });
  const initials = parts.join("").replace(/\s+/g, "").toLocaleLowerCase();
  PINYIN_CACHE.set(app, initials);
  return initials;
}

function subsequenceScore(text: string, query: string): number | null {
  let queryIndex = 0;
  let first = -1;
  let last = -1;
  let gaps = 0;

  for (let index = 0; index < text.length && queryIndex < query.length; index += 1) {
    if (text[index] !== query[queryIndex]) {
      continue;
    }
    if (first < 0) {
      first = index;
    }
    if (last >= 0) {
      gaps += index - last - 1;
    }
    last = index;
    queryIndex += 1;
  }

  if (queryIndex < query.length) {
    return null;
  }
  const span = last - first + 1;
  const spread = span - query.length;
  return Math.max(1, 560 - gaps * 3 - spread * 4 - first * 2);
}

/** 返回该应用的最佳匹配；没有命中时返回 null。 */
export function matchApplication(app: AppEntry, rawQuery: string): AppSearchHit | null {
  const query = normalizeQuery(rawQuery);
  if (query.length === 0) {
    return null;
  }

  const name = app.name.toLocaleLowerCase();
  const initials = initialsOf(app);
  const target = basenameWithoutExtension(app.target);
  const nameIndex = name.indexOf(query);

  if (name === query) {
    return { app, kind: "exact", score: 1000 };
  }
  if (name.startsWith(query)) {
    return { app, kind: "prefix", score: 900 - Math.min(120, name.length) };
  }
  if (initials.length > 0 && initials.startsWith(query)) {
    return { app, kind: "pinyin", score: 860 - Math.min(120, initials.length) };
  }

  const words = name.split(/[\s\-_.·]+/).filter((word) => word.length > 0);
  if (words.some((word) => word.startsWith(query))) {
    return { app, kind: "word", score: 820 };
  }
  if (nameIndex >= 0) {
    return { app, kind: "substring", score: 720 - Math.min(160, nameIndex * 3) };
  }
  if (initials.includes(query)) {
    return { app, kind: "pinyin", score: 650 };
  }
  if (query.length >= 2 && target.includes(query)) {
    return { app, kind: "target", score: 520 };
  }
  if (query.length >= 2) {
    const fuzzy = subsequenceScore(name, query) ?? subsequenceScore(initials, query);
    if (fuzzy !== null) {
      return { app, kind: "fuzzy", score: fuzzy };
    }
  }
  return null;
}

function compareHits(left: AppSearchHit, right: AppSearchHit): number {
  if (right.score !== left.score) {
    return right.score - left.score;
  }
  const rank = KIND_RANK[right.kind] - KIND_RANK[left.kind];
  if (rank !== 0) {
    return rank;
  }
  if (left.app.name.length !== right.app.name.length) {
    return left.app.name.length - right.app.name.length;
  }
  return left.app.name.localeCompare(right.app.name, "zh-Hans-CN");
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
  const budgetMs = options.budgetMs ?? 40;
  const now = options.now ?? Date.now;
  const deadline = now() + budgetMs;
  const bestByTarget = new Map<string, AppSearchHit>();
  let truncated = false;

  for (let index = 0; index < apps.length; index += 1) {
    if (options.isAborted?.() === true || now() > deadline) {
      truncated = true;
      break;
    }
    const app = apps[index];
    if (app === undefined) {
      continue;
    }
    const hit = matchApplication(app, rawQuery);
    if (hit === null) {
      continue;
    }
    const key = dedupeKey(hit.app);
    const existing = bestByTarget.get(key);
    if (existing === undefined || compareHits(hit, existing) < 0) {
      bestByTarget.set(key, hit);
    }
  }

  const hits = [...bestByTarget.values()].sort(compareHits).slice(0, limit);
  return { requestId, hits, truncated };
}
