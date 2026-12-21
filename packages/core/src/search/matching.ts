import { pinyin } from "pinyin-pro";
import type {
  AppEntry,
  AppMatchKind,
  CommandDescriptor,
  FileSearchHit,
  SearchHighlight,
} from "../contracts";
import { compactQuery, isLiteralQuery, normalizeQuery } from "./normalize";

interface Field {
  raw: string;
  text: string;
  chars: string[];
  compact: string;
  words: string[];
}

export interface PreparedEntry {
  titles: Field[];
  keywords: Field[];
  aliases: string[];
  path: string;
}

export interface PreparedQuery {
  text: string;
  chars: string[];
  compact: string;
  fuzzy: boolean;
}

const MAX_PREPARED_CACHE = 4096;
const appCache = new Map<string, PreparedEntry>();
const fileCache = new Map<string, PreparedEntry>();
const commandCache = new WeakMap<CommandDescriptor, PreparedEntry>();

function lruGet(cache: Map<string, PreparedEntry>, key: string): PreparedEntry | undefined {
  const value = cache.get(key);
  if (value !== undefined) {
    cache.delete(key);
    cache.set(key, value);
  }
  return value;
}

function lruSet(cache: Map<string, PreparedEntry>, key: string, value: PreparedEntry): void {
  if (cache.size >= MAX_PREPARED_CACHE) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  cache.set(key, value);
}

function field(raw: string): Field {
  const text = normalizeQuery(raw);
  return {
    raw,
    text,
    chars: Array.from(text),
    compact: compactQuery(text),
    words: text.split(" "),
  };
}

function aliases(raw: string): string[] {
  if (!/\p{Script=Han}/u.test(raw)) return [];
  return ["pinyin", "first"].map((pattern) =>
    compactQuery(
      normalizeQuery(
        pinyin(raw, {
          pattern: pattern as "pinyin" | "first",
          toneType: "none",
          type: "array",
          nonZh: "consecutive",
        }).join(""),
      ),
    ),
  );
}

export function prepareQuery(raw: string): PreparedQuery {
  const text = normalizeQuery(raw);
  const chars = Array.from(text);
  return {
    text,
    chars,
    compact: compactQuery(text),
    fuzzy: chars.length >= 2 && !isLiteralQuery(text),
  };
}

export function prepareApp(app: AppEntry): PreparedEntry {
  const key = `${app.id}\0${app.name}\0${app.target}`;
  let entry = lruGet(appCache, key);
  if (!entry) {
    entry = {
      titles: [field(app.name)],
      keywords: [],
      aliases: aliases(app.name),
      path: normalizeQuery(app.target),
    };
    lruSet(appCache, key, entry);
  }
  return entry;
}

export function prepareFile(file: FileSearchHit): PreparedEntry {
  const key = `${file.path}\0${file.name}\0${file.isDirectory ? 1 : 0}`;
  let entry = lruGet(fileCache, key);
  if (!entry) {
    const stem = file.isDirectory ? file.name : file.name.replace(/\.[^.]+$/, "");
    entry = {
      titles: [field(stem), field(file.name)],
      keywords: [],
      aliases: aliases(stem),
      path: normalizeQuery(file.path),
    };
    lruSet(fileCache, key, entry);
  }
  return entry;
}

export function prepareCommand(command: CommandDescriptor): PreparedEntry {
  let entry = commandCache.get(command);
  if (!entry) {
    const values = (command.matches ?? []).flatMap((match) =>
      match.type === "keyword" && match.mode === "fuzzy" && match.value.trim() ? [match.value] : [],
    );
    const titles =
      command.matches === undefined || values.includes(command.name) ? [command.name] : [];
    const keywords = values.filter((value) => value !== command.name);
    entry = {
      titles: titles.map(field),
      keywords: keywords.map(field),
      aliases: [...titles, ...keywords].flatMap(aliases),
      path: "",
    };
    commandCache.set(command, entry);
  }
  return entry;
}

/** 在快照加载时预计算；查询期只访问内存。 */
export function prepareSearchIndex(
  apps: readonly AppEntry[],
  files: readonly FileSearchHit[],
  commands: readonly CommandDescriptor[],
): void {
  apps.forEach(prepareApp);
  files.forEach(prepareFile);
  commands.forEach(prepareCommand);
}

function fuzzyScore(chars: string[], query: string[]): number | null {
  let cursor = 0;
  let first = -1;
  let last = -1;
  let consecutive = 0;
  for (let index = 0; index < chars.length && cursor < query.length; index++) {
    if (chars[index] !== query[cursor]) continue;
    if (first < 0) first = index;
    if (cursor > 0 && last === index - 1) consecutive++;
    last = index;
    cursor++;
  }
  if (cursor !== query.length) return null;
  const gaps = last - first + 1 - query.length;
  return Math.max(
    450,
    Math.min(
      600,
      600 - gaps * 12 - (chars.length - query.length) * 2 + Math.min(40, consecutive * 8),
    ),
  );
}

function matchField(
  value: Field,
  query: PreparedQuery,
  keyword = false,
): { kind: AppMatchKind; score: number } | null {
  if (value.text === query.text) return { kind: "exact", score: keyword ? 880 : 1000 };
  if (value.text.startsWith(query.text))
    return { kind: "prefix", score: (keyword ? 860 : 900) - Math.min(60, value.chars.length) };
  // 空白分词的完整词命中；连字符文件名按子串规则计分，与文档示例一致。
  if (!keyword && value.words.includes(query.text))
    return { kind: "word", score: 820 - Math.min(60, query.chars.length) };
  const index = value.text.indexOf(query.text);
  if (index >= 0) {
    const position = Array.from(value.text.slice(0, index)).length;
    const boundary = index === 0 || /[\s\-_.·/\\]/.test(value.text[index - 1]!);
    return {
      kind: "substring",
      score: keyword ? 700 : 720 + (boundary ? 20 : 0) - Math.min(60, position * 6),
    };
  }
  const compactIndex = query.compact ? value.compact.indexOf(query.compact) : -1;
  if (!keyword && compactIndex >= 0)
    return {
      kind: "compact",
      score: 700 - Math.min(40, Array.from(value.compact.slice(0, compactIndex)).length * 5),
    };
  if (query.fuzzy) {
    const score = fuzzyScore(value.chars, query.chars);
    if (score !== null)
      return { kind: "fuzzy", score: keyword ? Math.max(450, score - 60) : score };
  }
  return null;
}

/** 每条结果取最高字段分，路径只在所有名称字段未命中时兜底。 */
export function matchPrepared(
  entry: PreparedEntry,
  query: PreparedQuery,
): { kind: AppMatchKind; score: number; highlight?: SearchHighlight } | null {
  if (!query.text) return null;
  let best: { kind: AppMatchKind; score: number; highlight?: SearchHighlight } | null = null;
  for (const title of entry.titles) {
    const match = matchField(title, query);
    if (match && (!best || match.score > best.score))
      best = { ...match, highlight: { field: "title", text: title.raw, kind: match.kind } };
    if (best?.score === 1000) return best;
  }
  for (const keyword of entry.keywords) {
    const match = matchField(keyword, query, true);
    if (match && (!best || match.score > best.score))
      best = { ...match, highlight: { field: "keyword", text: keyword.raw, kind: match.kind } };
  }
  for (const alias of entry.aliases) {
    const score =
      alias === query.text
        ? 830
        : alias.startsWith(query.text)
          ? 790 - Math.min(60, Array.from(alias).length)
          : 0;
    if (score > (best?.score ?? 0)) best = { kind: "pinyin", score };
  }
  return best ?? (entry.path.includes(query.text) ? { kind: "target", score: 300 } : null);
}
