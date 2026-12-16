import type { CommandCandidate, CommandDescriptor, InputCapsule, InputKind } from "../contracts";

/** 胶囊底层类型只用于匹配与路由，摘要展示不影响这里。 */
export function capsuleKinds(capsule: InputCapsule | null): Set<InputKind> {
  const kinds = new Set<InputKind>();
  for (const item of capsule?.items ?? []) {
    kinds.add(item.kind === "files" ? "files" : item.kind);
  }
  return kinds;
}

export type ContentType =
  | "text"
  | "url"
  | "path"
  | "file"
  | "directory"
  | "email"
  | "number"
  | "ip"
  | "regex";

/** 声明式内容规则；匹配阶段只读文本，不执行插件或命令代码。 */
export interface ContentRule {
  id: string;
  inputKinds: InputKind[];
  types: ContentType[];
  regex?: string;
  regexFlags?: string;
  minLength?: number;
  maxLength?: number;
  commandIds: string[];
}

export type RegexCompileResult = { ok: true; regex: RegExp } | { ok: false; error: string };

const MAX_PATTERN_LENGTH = 200;
const MAX_INPUT_LENGTH = 2048;
const MAX_REGEX_CACHE = 256;
const SAFE_FLAGS = new Set(["i", "m", "s", "u"]);
const compiledRegexCache = new Map<string, RegexCompileResult>();

const DETECTORS: Record<"email" | "number", RegExp> = {
  email: /^[^\s@]+@[^\s@]+\.[^\s@]+$/,
  number: /^-?\d+(?:\.\d+)?$/,
};

function unsafePattern(pattern: string): string | null {
  if (pattern.length > MAX_PATTERN_LENGTH) {
    return `正则长度超过 ${MAX_PATTERN_LENGTH}`;
  }
  if (/\\[1-9]/.test(pattern)) {
    return "不支持反向引用";
  }
  if (/\(\?[<>=!]|\(\?\(|\(\?>|\(\?R|\(\?&/.test(pattern)) {
    return "不支持前瞻、后顾、条件或递归语法";
  }
  // 嵌套量词是 ReDoS 的常见来源；显式拒绝而不是依赖运行时超时。
  if (/\([^)]*[+*][^)]*\)\s*(?:[+*]|\{\d*,?\d*\})/.test(pattern)) {
    return "不允许嵌套量词";
  }
  if (/\([^)]*\|[^)]*\)\s*(?:[+*]|\{\d*,?\d*\})/.test(pattern)) {
    return "不允许在重复组中使用选择分支";
  }
  return null;
}

/** 注册时校验并编译正则；拒绝回引、后顾与嵌套量词。结果按上限缓存。 */
export function compileSafeRegex(source: string, flags = ""): RegexCompileResult {
  const cacheKey = `${flags}\u0000${source}`;
  const cached = compiledRegexCache.get(cacheKey);
  if (cached) {
    compiledRegexCache.delete(cacheKey);
    compiledRegexCache.set(cacheKey, cached);
    return cached;
  }
  const store = (result: RegexCompileResult): RegexCompileResult => {
    if (compiledRegexCache.size >= MAX_REGEX_CACHE) {
      const oldest = compiledRegexCache.keys().next().value;
      if (oldest !== undefined) compiledRegexCache.delete(oldest);
    }
    compiledRegexCache.set(cacheKey, result);
    return result;
  };
  const reason = unsafePattern(source);
  if (reason) {
    return store({ ok: false, error: reason });
  }
  for (const flag of flags) {
    if (!SAFE_FLAGS.has(flag)) {
      return store({ ok: false, error: `不支持的标志 ${flag}` });
    }
  }
  try {
    return store({ ok: true, regex: new RegExp(source, flags) });
  } catch (error) {
    return store({ ok: false, error: `正则无效：${String(error)}` });
  }
}

export interface ContentRuleValidation {
  ok: boolean;
  errors: string[];
}

/** 规则在注册时一次性校验；非法规则不参与匹配。 */
export function validateContentRules(rules: readonly ContentRule[]): ContentRuleValidation {
  const errors: string[] = [];
  const ids = new Set<string>();
  for (const [index, rule] of rules.entries()) {
    if (!rule.id || ids.has(rule.id)) {
      errors.push(`第 ${index + 1} 条规则缺少唯一 id`);
    }
    ids.add(rule.id);
    if (rule.types.length === 0) {
      errors.push(`${rule.id} 未声明内容类型`);
    }
    if (rule.commandIds.length === 0) {
      errors.push(`${rule.id} 未绑定命令`);
    }
    if (rule.types.includes("regex") && !rule.regex) {
      errors.push(`${rule.id} 缺少正则`);
    }
    if (rule.regex) {
      const compiled = compileSafeRegex(rule.regex, rule.regexFlags);
      if (!compiled.ok) {
        errors.push(`${rule.id}: ${compiled.error}`);
      }
    }
    for (const bound of ["minLength", "maxLength"] as const) {
      const value = rule[bound];
      if (value !== undefined && (!Number.isInteger(value) || value < 0)) {
        errors.push(`${rule.id} 的 ${bound} 必须是非负整数`);
      }
    }
    if (
      rule.minLength !== undefined &&
      rule.maxLength !== undefined &&
      rule.minLength > rule.maxLength
    ) {
      errors.push(`${rule.id} 的 minLength 不能大于 maxLength`);
    }
  }
  return { ok: errors.length === 0, errors };
}

function isPathLike(text: string): boolean {
  if (text.startsWith('"') && text.endsWith('"')) text = text.slice(1, -1);
  if (/^[a-zA-Z]:[\\/]/.test(text) || /^\\\\[^\\]+\\/.test(text)) {
    return true;
  }
  return text.startsWith("/") && text.split("/").length > 2;
}

function isHttpUrl(text: string): boolean {
  if (!/^https?:\/\//i.test(text) || /\s/.test(text)) {
    return false;
  }
  try {
    const url = new URL(text);
    return (url.protocol === "http:" || url.protocol === "https:") && url.hostname.length > 0;
  } catch {
    return false;
  }
}

function isIp(text: string): boolean {
  if (/^(?:\d{1,3}\.){3}\d{1,3}$/.test(text)) {
    return text
      .split(".")
      .every((part) => Number(part) <= 255 && (part === "0" || !part.startsWith("0")));
  }
  if (!text.includes(":") || /[\s%[\]]/.test(text)) return false;
  try {
    return new URL(`http://[${text}]/`).hostname.startsWith("[");
  } catch {
    return false;
  }
}

function isEndAnchoredSingleLine(pattern: string, flags = ""): boolean {
  return !flags.includes("m") && pattern.endsWith("$");
}

function matchRuleScore(
  rule: ContentRule,
  text: string,
  rawLength: number,
  capsule: InputCapsule | null,
): number | null {
  if (
    (rule.minLength !== undefined && text.length < rule.minLength) ||
    (rule.maxLength !== undefined && text.length > rule.maxLength)
  ) {
    return null;
  }
  const regexBudgetExceeded = rawLength > MAX_INPUT_LENGTH;
  if (rule.regex) {
    if (regexBudgetExceeded && isEndAnchoredSingleLine(rule.regex, rule.regexFlags)) {
      return null;
    }
    const compiled = compileSafeRegex(rule.regex, rule.regexFlags);
    const sample = regexBudgetExceeded ? text.slice(0, MAX_INPUT_LENGTH) : text;
    if (!compiled.ok || !compiled.regex.test(sample)) return null;
  }
  const paths = (capsule?.items ?? []).filter((item) => item.kind === "files");
  for (const type of rule.types) {
    if (type === "text") {
      continue;
    }
    if (type === "url") {
      if (isHttpUrl(text)) {
        return 720;
      }
      continue;
    }
    if (type === "file" || type === "directory") {
      if (paths.some((item) => item.kinds?.includes(type === "file" ? "file" : "folder"))) {
        return 840;
      }
      continue;
    }
    if (type === "path" && paths.some((item) => item.paths.length > 0)) {
      return 840;
    }
    if (type === "regex") {
      if (rule.regex) return 720;
      continue;
    }
    // 其余正则类判定保留预算；通用文本、URL 与已通过前缀预算校验的自定义正则不受阻断。
    if (regexBudgetExceeded) {
      continue;
    }
    if (type === "path") {
      if (isPathLike(text)) {
        return 720;
      }
      continue;
    }
    if (type === "ip") {
      if (isIp(text)) return 720;
      continue;
    }
    if (DETECTORS[type].test(text)) {
      return 720;
    }
  }
  return text.length > 0 && rule.types.includes("text") ? 600 : null;
}

function inputAccepted(rule: ContentRule, capsule: InputCapsule | null, hasText: boolean): boolean {
  if (rule.inputKinds.length === 0) {
    return true;
  }
  const kinds = capsuleKinds(capsule);
  if (hasText || kinds.size === 0) {
    kinds.add("text");
  }
  return rule.inputKinds.some((kind) => kinds.has(kind));
}

export interface ContentMatch {
  ruleId: string;
  commandIds: string[];
  score: number;
}

/** 多类型逐项匹配；归一化只用于判定，不修改业务原文。 */
export function matchContentRules(
  rules: readonly ContentRule[],
  rawText: string,
  capsule: InputCapsule | null,
): ContentMatch[] {
  const text = rawText.trim();
  if (!text && !capsule?.items.some((item) => item.kind === "files" && item.paths.length > 0)) {
    return [];
  }
  const matches: ContentMatch[] = [];
  for (const rule of rules) {
    if (!inputAccepted(rule, capsule, text.length > 0)) {
      continue;
    }
    const score = matchRuleScore(rule, text, rawText.length, capsule);
    if (score === null) {
      continue;
    }
    matches.push({ ruleId: rule.id, commandIds: [...rule.commandIds], score });
  }
  return matches;
}

/** 内容规则只把宿主已声明的命令加入候选，不构造 handler。 */
export function contentCandidates(
  matches: readonly ContentMatch[],
  commands: readonly CommandDescriptor[],
): CommandCandidate[] {
  const scores = new Map<string, number>();
  for (const match of matches) {
    for (const id of match.commandIds) {
      scores.set(id, Math.max(scores.get(id) ?? 0, match.score));
    }
  }
  return commands
    .filter((command) => scores.has(command.id))
    .map((command) => ({ command, score: scores.get(command.id)! }));
}

/** 将命令自身的 matches 投影到内容规则引擎，不依赖特定命令 ID。 */
export function commandContentRules(commands: readonly CommandDescriptor[]): ContentRule[] {
  return commands.flatMap((command) =>
    (command.matches ?? []).flatMap((match, index): ContentRule[] => {
      if (match.type === "keyword" || match.type === "image" || match.type === "window") return [];
      const text = match.type === "text" ? match : undefined;
      const type: ContentType = text
        ? (text.format ?? (text.regexp ? "regex" : "text"))
        : match.type === "folder"
          ? "directory"
          : match.type === "paths"
            ? "path"
            : "file";
      return [
        {
          id: `${command.id}:${index}`,
          inputKinds: text ? ["text"] : ["files"],
          types: [type],
          regex: text?.regexp,
          regexFlags: text?.regexpFlags,
          minLength: text?.minLength,
          maxLength: text?.maxLength,
          commandIds: [command.id],
        },
      ];
    }),
  );
}

/** 文本胶囊优先于查询，业务原文保持完整；规则以 OR 生成候选。 */
export function matchCommandContents(
  commands: readonly CommandDescriptor[],
  rawQuery: string,
  capsule: InputCapsule | null,
): CommandCandidate[] {
  const text =
    capsule?.items
      .filter((item) => item.kind === "text")
      .map((item) => item.text)
      .join("\n") || rawQuery;
  const candidates = contentCandidates(
    matchContentRules(
      commandContentRules(commands).filter((rule) => rule.inputKinds.includes("text")),
      text,
      capsule,
    ),
    commands,
  );
  for (const command of commands) {
    for (const rule of command.matches ?? []) {
      if (rule.type === "keyword" || rule.type === "text" || rule.type === "window") continue;
      if (matchesBinaryContent(rule, capsule)) candidates.push({ command, score: 840 });
    }
  }
  const best = new Map<string, CommandCandidate>();
  for (const candidate of candidates) {
    if ((best.get(candidate.command.id)?.score ?? 0) < candidate.score)
      best.set(candidate.command.id, candidate);
  }
  return [...best.values()];
}

function inRange(value: number, min?: number, max?: number): boolean {
  return (min === undefined || value >= min) && (max === undefined || value <= max);
}

function matchesBinaryContent(
  rule: Exclude<import("../contracts").CommandMatchRule, { type: "text" | "keyword" | "window" }>,
  capsule: InputCapsule | null,
): boolean {
  if (rule.type === "image") {
    return (capsule?.items ?? []).some(
      (item) =>
        item.kind === "image" &&
        inRange(item.width, rule.minWidth, rule.maxWidth) &&
        inRange(item.height, rule.minHeight, rule.maxHeight) &&
        (!rule.mimeTypes ||
          (item.mimeType !== undefined && rule.mimeTypes.includes(item.mimeType))),
    );
  }
  const paths = (capsule?.items ?? []).flatMap((item) =>
    item.kind === "files"
      ? item.paths.map((path, index) => ({ path, kind: item.kinds?.[index] }))
      : [],
  );
  const items = rule.type === "paths" ? paths : paths.filter((item) => item.kind === rule.type);
  if (!items.length || !inRange(items.length, rule.minCount, rule.maxCount)) return false;
  return items.every((item) => {
    if (!item.kind) return false;
    if (rule.type === "paths") return !rule.itemTypes || rule.itemTypes.includes(item.kind);
    if (item.kind !== rule.type) return false;
    if (rule.type === "folder" || !rule.extensions) return true;
    const name = item.path.split(/[\\/]/).at(-1) ?? "";
    const extension = name.includes(".") ? name.split(".").at(-1)!.toLowerCase() : "";
    return rule.extensions.some((allowed) => allowed.toLowerCase() === extension);
  });
}

/** 配置加载时校验 matches；搜索期不执行命令或业务代码。 */
export function validateCommandMatches(
  commands: readonly CommandDescriptor[],
): ContentRuleValidation {
  const { errors } = validateContentRules(commandContentRules(commands));
  for (const command of commands) {
    for (const match of command.matches ?? []) {
      for (const [key, value] of Object.entries(match)) {
        if (
          /^(min|max)(Count|Width|Height)$/.test(key) &&
          (typeof value !== "number" || !Number.isInteger(value) || value < 0)
        )
          errors.push(`${command.id} 的 ${key} 必须是非负整数`);
      }
      for (const suffix of ["Count", "Width", "Height"]) {
        const bounds = match as unknown as Record<string, number>;
        if ((bounds[`min${suffix}`] ?? 0) > (bounds[`max${suffix}`] ?? Infinity))
          errors.push(`${command.id} 的 min${suffix} 不能大于 max${suffix}`);
      }
      if (
        match.type === "file" &&
        match.extensions?.some((extension) => !/^[a-z0-9]+$/i.test(extension))
      )
        errors.push(`${command.id} 的扩展名格式无效`);
      if (
        match.type === "image" &&
        match.mimeTypes?.some((mime) => !/^image\/(png|jpeg|gif|webp|bmp)$/.test(mime))
      )
        errors.push(`${command.id} 的 MIME 无效`);
      if (match.type !== "keyword") continue;
      if (!match.value.trim()) errors.push(`${command.id} 的 keyword 不能为空`);
      if (match.mode === "regexp") {
        const compiled = compileSafeRegex(match.value);
        if (!compiled.ok) errors.push(`${command.id}: ${compiled.error}`);
      }
    }
  }
  return { ok: errors.length === 0, errors };
}
