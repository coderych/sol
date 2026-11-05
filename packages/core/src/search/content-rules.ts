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
const SAFE_FLAGS = new Set(["i", "m", "s", "u"]);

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

/** 注册时校验并编译正则；拒绝回引、后顾与嵌套量词。 */
export function compileSafeRegex(source: string, flags = ""): RegexCompileResult {
  const reason = unsafePattern(source);
  if (reason) {
    return { ok: false, error: reason };
  }
  for (const flag of flags) {
    if (!SAFE_FLAGS.has(flag)) {
      return { ok: false, error: `不支持的标志 ${flag}` };
    }
  }
  try {
    return { ok: true, regex: new RegExp(source, flags) };
  } catch (error) {
    return { ok: false, error: `正则无效：${String(error)}` };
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
  if (rule.regex) {
    if (rawLength > MAX_INPUT_LENGTH) return null;
    const compiled = compileSafeRegex(rule.regex, rule.regexFlags);
    if (!compiled.ok || !compiled.regex.test(text)) return null;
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
    // 正则类判定保留预算；通用文本与 URL 解析使用完整内容。
    if (rawLength > MAX_INPUT_LENGTH) {
      continue;
    }
    if (type === "path") {
      if (isPathLike(text)) {
        return 720;
      }
      continue;
    }
    if (type === "regex") {
      if (rule.regex) return 720;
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
      if (match.type === "keyword") return [];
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
  return contentCandidates(
    matchContentRules(commandContentRules(commands), text, capsule),
    commands,
  );
}

/** 配置加载时校验 matches；搜索期不执行命令或业务代码。 */
export function validateCommandMatches(
  commands: readonly CommandDescriptor[],
): ContentRuleValidation {
  const { errors } = validateContentRules(commandContentRules(commands));
  for (const command of commands) {
    for (const match of command.matches ?? []) {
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
