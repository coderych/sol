import type { CommandCandidate, CommandDescriptor, InputCapsule, InputKind } from "../contracts";
import { capsuleKinds } from "./commands";

export type ContentType = "url" | "path" | "email" | "number" | "regex";

/** 声明式内容规则；匹配阶段只读文本，不执行插件或命令代码。 */
export interface ContentRule {
  id: string;
  inputKinds: InputKind[];
  types: ContentType[];
  regex?: string;
  regexFlags?: string;
  commandIds: string[];
}

export type RegexCompileResult = { ok: true; regex: RegExp } | { ok: false; error: string };

const MAX_PATTERN_LENGTH = 200;
const MAX_INPUT_LENGTH = 2048;
const SAFE_FLAGS = new Set(["i", "m", "s", "u"]);

const DETECTORS: Record<Exclude<ContentType, "regex" | "path">, RegExp> = {
  url: /^https?:\/\/[^\s]+$/i,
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
  }
  return { ok: errors.length === 0, errors };
}

function isPathLike(text: string): boolean {
  if (/^[a-zA-Z]:[\\/]/.test(text) || /^\\\\[^\\]+\\/.test(text)) {
    return true;
  }
  return text.startsWith("/") && text.split("/").length > 2;
}

function matchesRule(rule: ContentRule, text: string): boolean {
  for (const type of rule.types) {
    if (type === "path") {
      if (isPathLike(text)) {
        return true;
      }
      continue;
    }
    if (type === "regex") {
      if (!rule.regex) {
        continue;
      }
      const compiled = compileSafeRegex(rule.regex, rule.regexFlags);
      if (compiled.ok && compiled.regex.test(text)) {
        return true;
      }
      continue;
    }
    if (DETECTORS[type].test(text)) {
      return true;
    }
  }
  return false;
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
}

/** 多类型逐项匹配；归一化只用于判定，不修改业务原文。 */
export function matchContentRules(
  rules: readonly ContentRule[],
  rawText: string,
  capsule: InputCapsule | null,
): ContentMatch[] {
  const text = rawText.length > MAX_INPUT_LENGTH ? rawText.slice(0, MAX_INPUT_LENGTH) : rawText;
  if (text.trim().length === 0) {
    return [];
  }
  const matches: ContentMatch[] = [];
  const hasText = text.trim().length > 0;
  for (const rule of rules) {
    if (!inputAccepted(rule, capsule, hasText) || !matchesRule(rule, text.trim())) {
      continue;
    }
    matches.push({ ruleId: rule.id, commandIds: [...rule.commandIds] });
  }
  return matches;
}

/** 内容规则只把宿主已声明的命令加入候选，不构造 handler。 */
export function contentCandidates(
  matches: readonly ContentMatch[],
  commands: readonly CommandDescriptor[],
): CommandCandidate[] {
  const ids = new Set(matches.flatMap((match) => match.commandIds));
  return commands
    .filter((command) => ids.has(command.id))
    .map((command) => ({ command, score: 1200 }));
}

/** 默认宿主规则：网址、路径与邮箱产生明确命令候选。 */
export const DEFAULT_CONTENT_RULES: readonly ContentRule[] = [
  {
    id: "host:url",
    inputKinds: ["text"],
    types: ["url"],
    commandIds: ["sol:open-url", "sol:copy-text"],
  },
  {
    id: "host:path",
    inputKinds: ["text", "files"],
    types: ["path"],
    commandIds: ["sol:reveal-path", "sol:copy-text"],
  },
  {
    id: "host:email",
    inputKinds: ["text"],
    types: ["email"],
    commandIds: ["sol:copy-text"],
  },
];
