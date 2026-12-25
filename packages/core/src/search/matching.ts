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
  boundaries: boolean[];
  compact: string;
  words: string[];
}

interface PinyinUnit {
  han: boolean;
  raw: string;
  readings: string[];
}

interface PinyinSource {
  fullLen: number;
  firstLen: number;
  units: PinyinUnit[];
}

export interface PreparedEntry {
  titles: Field[];
  keywords: Field[];
  pinyinSources: PinyinSource[];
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
const charReadingsCache = new Map<string, string[]>();

const HAN_CHAR_RE = /\p{Script=Han}/u;
const ASCII_LETTER_RE = /[a-z]/;
const SEPARATOR_RE = /[\s\-_.·/\\]/;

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

/** 识别词首边界：首字符、分隔符后、或驼峰大写转换点。 */
function computeBoundaries(raw: string, normalizedChars: string[]): boolean[] {
  const n = normalizedChars.length;
  const boundaries = Array.from({ length: n }, () => false);
  if (n === 0) return boundaries;
  boundaries[0] = true;
  for (let i = 1; i < n; i++) {
    if (SEPARATOR_RE.test(normalizedChars[i - 1]!)) {
      boundaries[i] = true;
    }
  }
  // 当原始字符串与规范化长度一致时补充驼峰词首边界（如 WeChatDevTools）。
  const rawCollapsed = raw
    .normalize("NFKC")
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .normalize("NFC")
    .replace(/\s+/g, " ")
    .trim();
  const rawChars = Array.from(rawCollapsed);
  if (rawChars.length === n) {
    for (let i = 1; i < n; i++) {
      const prev = rawChars[i - 1]!;
      const curr = rawChars[i]!;
      const isCurrUpper = curr !== curr.toLowerCase() && curr === curr.toUpperCase();
      const isPrevLower = prev !== prev.toUpperCase() && prev === prev.toLowerCase();
      if (isCurrUpper && isPrevLower) {
        boundaries[i] = true;
      }
    }
  }
  return boundaries;
}

function field(raw: string): Field {
  const text = normalizeQuery(raw);
  const chars = Array.from(text);
  return {
    raw,
    text,
    chars,
    boundaries: computeBoundaries(raw, chars),
    compact: compactQuery(text),
    words: text.split(" "),
  };
}

function charMultipleReadings(char: string): string[] {
  let cached = charReadingsCache.get(char);
  if (!cached) {
    const raw = pinyin(char, { toneType: "none", multiple: true, type: "array" });
    const deduped: string[] = [];
    for (const item of raw) {
      const normalized = compactQuery(normalizeQuery(item));
      if (normalized && !deduped.includes(normalized)) {
        deduped.push(normalized);
      }
    }
    cached = deduped;
    charReadingsCache.set(char, cached);
  }
  return cached;
}

function buildPinyinSource(raw: string): PinyinSource | null {
  if (!HAN_CHAR_RE.test(raw)) return null;
  const contextTokens = pinyin(raw, {
    pattern: "pinyin",
    toneType: "none",
    type: "array",
    nonZh: "consecutive",
  });
  const firstTokens = pinyin(raw, {
    pattern: "first",
    toneType: "none",
    type: "array",
    nonZh: "consecutive",
  });
  const fullLen = Array.from(compactQuery(normalizeQuery(contextTokens.join("")))).length;
  const firstLen = Array.from(compactQuery(normalizeQuery(firstTokens.join("")))).length;

  // 将原始文本按「单个汉字 / 连续非汉字片段」拆分为与 contextTokens 一一对应的单元。
  const rawChunks: Array<{ han: boolean; text: string }> = [];
  let nonHanBuf = "";
  for (const ch of raw) {
    if (HAN_CHAR_RE.test(ch)) {
      if (nonHanBuf) {
        rawChunks.push({ han: false, text: nonHanBuf });
        nonHanBuf = "";
      }
      rawChunks.push({ han: true, text: ch });
    } else {
      nonHanBuf += ch;
    }
  }
  if (nonHanBuf) {
    rawChunks.push({ han: false, text: nonHanBuf });
  }

  const units: PinyinUnit[] = [];
  for (let i = 0; i < rawChunks.length; i++) {
    const chunk = rawChunks[i]!;
    if (chunk.han) {
      const primary = compactQuery(normalizeQuery(contextTokens[i] ?? ""));
      const readings: string[] = [];
      if (primary) readings.push(primary);
      for (const alt of charMultipleReadings(chunk.text)) {
        if (!readings.includes(alt)) readings.push(alt);
      }
      units.push({
        han: true,
        raw: normalizeQuery(chunk.text),
        readings,
      });
    } else {
      const compact = compactQuery(normalizeQuery(chunk.text));
      if (compact) {
        units.push({
          han: false,
          raw: compact,
          readings: [compact],
        });
      }
    }
  }
  if (units.length === 0) return null;
  return { fullLen, firstLen, units };
}

function buildPinyinSources(values: readonly string[]): PinyinSource[] {
  const sources: PinyinSource[] = [];
  for (const value of values) {
    const source = buildPinyinSource(value);
    if (source) sources.push(source);
  }
  return sources;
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
  const rawKeywords = app.keywords ?? [];
  const key = `${app.id}\0${app.name}\0${app.target}\0${rawKeywords.join("\u0001")}`;
  let entry = lruGet(appCache, key);
  if (!entry) {
    const titleField = field(app.name);
    const seen = new Set([titleField.text]);
    const keywordFields: Field[] = [];
    for (const kw of rawKeywords) {
      if (!kw.trim()) continue;
      const kwField = field(kw);
      if (!kwField.text || seen.has(kwField.text)) continue;
      seen.add(kwField.text);
      keywordFields.push(kwField);
    }
    entry = {
      titles: [titleField],
      keywords: keywordFields,
      pinyinSources: buildPinyinSources([app.name, ...keywordFields.map((k) => k.raw)]),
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
      pinyinSources: buildPinyinSources([stem]),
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
      pinyinSources: buildPinyinSources([...titles, ...keywords]),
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

/**
 * 寻找最优模糊子序列匹配下标，兼顾词首边界、连续命中和紧凑跨度；
 * 与高亮模块共用，保证评分位置与界面高亮一致。
 */
export function findFuzzyMatchIndices(
  chars: readonly string[],
  query: readonly string[],
  boundaries?: readonly boolean[],
): number[] | null {
  const n = chars.length;
  const m = query.length;
  if (m === 0 || m > n) return null;

  // 先做 O(n) 快检，未命中直接返回，避免分配 DP 数组。
  let quickCursor = 0;
  for (let i = 0; i < n && quickCursor < m; i++) {
    if (chars[i] === query[quickCursor]) quickCursor++;
  }
  if (quickCursor !== m) return null;

  // 超长字符串回退线性贪心，保持常数级开销。
  if (n > 128 || m > 32) {
    const indices: number[] = [];
    let cursor = 0;
    for (let i = 0; i < n && cursor < m; i++) {
      if (chars[i] === query[cursor]) {
        indices.push(i);
        cursor++;
      }
    }
    return indices;
  }

  const isBoundary = (index: number): boolean =>
    boundaries ? Boolean(boundaries[index]) : index === 0 || SEPARATOR_RE.test(chars[index - 1]!);

  const NEG_INF = -1e9;
  const dp = new Int32Array(m * n).fill(NEG_INF);
  const parent = new Int32Array(m * n).fill(-1);

  for (let i = 0; i < n; i++) {
    if (chars[i] === query[0]) {
      dp[i] = (isBoundary(i) ? 30 : 0) - i;
    }
  }

  for (let q = 1; q < m; q++) {
    const rowOffset = q * n;
    const prevRowOffset = (q - 1) * n;
    for (let i = q; i < n; i++) {
      if (chars[i] !== query[q]) continue;
      const boundaryBonus = isBoundary(i) ? 25 : 0;
      let bestScore = NEG_INF;
      let bestPrev = -1;
      for (let prev = q - 1; prev < i; prev++) {
        const prevScore = dp[prevRowOffset + prev]!;
        if (prevScore === NEG_INF) continue;
        const step = prev + 1 === i ? 40 : -(i - prev - 1) * 12;
        const candidate = prevScore + step + boundaryBonus;
        if (candidate > bestScore) {
          bestScore = candidate;
          bestPrev = prev;
        }
      }
      if (bestPrev >= 0) {
        dp[rowOffset + i] = bestScore;
        parent[rowOffset + i] = bestPrev;
      }
    }
  }

  const lastRowOffset = (m - 1) * n;
  let bestEnd = -1;
  let bestTotal = NEG_INF;
  for (let i = m - 1; i < n; i++) {
    const score = dp[lastRowOffset + i]!;
    if (score > bestTotal) {
      bestTotal = score;
      bestEnd = i;
    }
  }
  if (bestEnd < 0) return null;

  const indices = Array.from({ length: m }, () => 0);
  let cursor = bestEnd;
  for (let q = m - 1; q >= 0; q--) {
    indices[q] = cursor;
    cursor = parent[q * n + cursor]!;
  }
  return indices;
}

function fuzzyScore(fieldValue: Field, query: readonly string[]): number | null {
  const indices = findFuzzyMatchIndices(fieldValue.chars, query, fieldValue.boundaries);
  if (!indices) return null;
  const first = indices[0]!;
  const last = indices[indices.length - 1]!;
  let consecutive = 0;
  for (let i = 1; i < indices.length; i++) {
    if (indices[i]! === indices[i - 1]! + 1) consecutive++;
  }
  const gaps = last - first + 1 - query.length;
  return Math.max(
    450,
    Math.min(
      600,
      600 -
        gaps * 12 -
        (fieldValue.chars.length - query.length) * 2 +
        Math.min(40, consecutive * 8),
    ),
  );
}

/**
 * 音节级拼音匹配：支持全拼、首字母、多音字、带空格拼音、简拼+全拼混输、
 * 中拼混输（如 wx开发、微信kfz）以及从词中开始的拼音/首字母（如 huiyi、kfz、llq）。
 */
function matchPinyinSource(source: PinyinSource, queryCompact: string): number {
  if (!queryCompact || !ASCII_LETTER_RE.test(queryCompact)) return 0;
  const units = source.units;
  const qLen = queryCompact.length;
  let bestScore = 0;

  for (let start = 0; start < units.length; start++) {
    // 词中拼音匹配要求至少 2 个字符，避免单字母拉出大量无关中文项。
    if (start > 0 && qLen < 2) break;

    const visited = new Set<number>();
    const dfs = (unitIdx: number, qPos: number, usedFull: boolean, partialEnd: boolean): void => {
      if (qPos === qLen) {
        const matchedToEnd = unitIdx === units.length && !partialEnd;
        let score: number;
        if (start === 0) {
          if (matchedToEnd) {
            score = 830;
          } else {
            const aliasLen = usedFull ? source.fullLen : source.firstLen;
            score = 790 - Math.min(60, aliasLen);
          }
        } else {
          const base = matchedToEnd ? 740 : 710;
          score = base - Math.min(60, start * 6);
        }
        if (score > bestScore) bestScore = score;
        return;
      }
      if (unitIdx >= units.length) return;

      const stateKey =
        ((unitIdx * (qLen + 1) + qPos) << 2) | (usedFull ? 2 : 0) | (partialEnd ? 1 : 0);
      if (visited.has(stateKey)) return;
      visited.add(stateKey);

      const unit = units[unitIdx]!;
      const rem = queryCompact.slice(qPos);

      if (unit.han) {
        // 1. 直接匹配原汉字（中拼混输如 wx开发、微信kfz）
        if (rem.startsWith(unit.raw)) {
          dfs(unitIdx + 1, qPos + unit.raw.length, true, false);
        }
        // 2. 匹配所有读音的全拼、首字母与查询末尾拼音前缀
        const triedFirst = new Set<string>();
        for (const reading of unit.readings) {
          if (!reading) continue;
          if (rem.startsWith(reading)) {
            dfs(unitIdx + 1, qPos + reading.length, true, false);
          }
          const first = reading[0]!;
          if (rem[0] === first && !triedFirst.has(first)) {
            triedFirst.add(first);
            dfs(unitIdx + 1, qPos + 1, usedFull, false);
          }
          if (rem.length > 1 && rem.length < reading.length && reading.startsWith(rem)) {
            dfs(unitIdx + 1, qLen, true, true);
          }
        }
      } else {
        if (rem.startsWith(unit.raw)) {
          dfs(unitIdx + 1, qPos + unit.raw.length, true, false);
        } else if (unit.raw.startsWith(rem)) {
          dfs(unitIdx + 1, qLen, true, true);
        }
      }
    };

    dfs(start, 0, false, false);
    if (bestScore === 830) return 830;
  }

  return bestScore;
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
    const boundary = index === 0 || SEPARATOR_RE.test(value.text[index - 1]!);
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
    const score = fuzzyScore(value, query.chars);
    if (score !== null)
      return { kind: "fuzzy", score: keyword ? Math.max(450, score - 60) : score };
  }
  return null;
}

function matchSingleQuery(
  entry: PreparedEntry,
  query: PreparedQuery,
): { kind: AppMatchKind; score: number; highlight?: SearchHighlight } | null {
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
  if (query.compact) {
    for (const source of entry.pinyinSources) {
      const score = matchPinyinSource(source, query.compact);
      if (score > (best?.score ?? 0)) best = { kind: "pinyin", score };
    }
  }
  return best;
}

/** 每条结果取最高字段分，支持空格多词乱序兜底，路径只在所有名称字段未命中时兜底。 */
export function matchPrepared(
  entry: PreparedEntry,
  query: PreparedQuery,
): { kind: AppMatchKind; score: number; highlight?: SearchHighlight } | null {
  if (!query.text) return null;
  const direct = matchSingleQuery(entry, query);
  if (direct) return direct;

  // 含空格的多词查询（如「微信 工具」「code studio」「wechat tools」）：要求每个词都命中名称/关键词/拼音。
  if (query.text.includes(" ")) {
    const terms = query.text.split(" ").filter(Boolean);
    if (terms.length >= 2) {
      let sum = 0;
      let min = Infinity;
      let allMatched = true;
      for (const term of terms) {
        const hit = matchSingleQuery(entry, prepareQuery(term));
        if (!hit) {
          allMatched = false;
          break;
        }
        sum += hit.score;
        if (hit.score < min) min = hit.score;
      }
      if (allMatched) {
        const avg = sum / terms.length;
        const score = Math.max(450, Math.min(740, Math.round((min * 0.4 + avg * 0.6) * 0.85)));
        return { kind: "fuzzy", score };
      }
    }
  }

  return entry.path.includes(query.text) ? { kind: "target", score: 300 } : null;
}
