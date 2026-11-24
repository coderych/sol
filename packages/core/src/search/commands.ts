import type {
  CommandCandidate,
  CommandDescriptor,
  CommandInvocation,
  CommandMatchRule,
  InputCapsule,
  InputKind,
} from "../contracts";
import { matchPrepared, prepareCommand, prepareQuery } from "./matching";
import { normalizeQuery } from "./normalize";
import { capsuleKinds, compileSafeRegex, matchCommandContents } from "./content-rules";

function acceptsInput(command: CommandDescriptor, kinds: Set<InputKind>): boolean {
  const accepts = command.accepts ?? [];
  return accepts.length === 0 || accepts.some((kind) => kinds.has(kind));
}

function matchKeywordRule(
  rule: Extract<CommandMatchRule, { type: "keyword" }>,
  rawQuery: string,
): Omit<CommandCandidate, "command"> | null {
  const query = prepareQuery(rawQuery);
  if (!query.text || !rule.value.trim()) return null;
  const value = normalizeQuery(rule.value);
  switch (rule.mode ?? "exact") {
    case "exact":
      return query.text === value ? { score: 1000 } : null;
    case "prefix":
      return query.text.startsWith(value) ? { score: 940 } : null;
    case "regexp": {
      if (rawQuery.length > 2048) return null;
      const compiled = compileSafeRegex(rule.value);
      return compiled.ok && compiled.regex.test(rawQuery) ? { score: 920 } : null;
    }
  }
  return null;
}

/**
 * 依赖输入内容或正则触发的动作命令（复制文本、网页搜索、打开链接等）
 * 不能从空输入独立执行；UI 面板可以独立打开，不受限制。
 */
export function commandNeedsInput(command: CommandDescriptor): boolean {
  if (command.type === "ui") return false;
  return (command.matches ?? []).some((rule) => rule.type !== "keyword" || rule.mode === "regexp");
}

/**
 * 名称、关键词和声明式 matches 统一产生候选；只返回元数据，不调用 handler。
 * 显式 matches 以 OR 匹配；未声明时保留原有名称和胶囊类型匹配。
 */
export function matchCommands(
  commands: readonly CommandDescriptor[],
  rawQuery: string,
  capsule: InputCapsule | null,
): CommandCandidate[] {
  const query = prepareQuery(rawQuery);
  const kinds = capsuleKinds(capsule);
  const bestById = new Map<string, CommandCandidate>();

  for (const command of commands) {
    if (command.matches !== undefined) {
      const fuzzy = query.text ? matchPrepared(prepareCommand(command), query) : null;
      const existing = bestById.get(command.id);
      if (fuzzy && (existing === undefined || existing.score < fuzzy.score)) {
        bestById.set(command.id, { command, score: fuzzy.score, highlight: fuzzy.highlight });
      }
      for (const rule of command.matches) {
        if (rule.type !== "keyword" || rule.mode === "fuzzy") continue;
        const match = matchKeywordRule(rule, rawQuery);
        const existing = bestById.get(command.id);
        if (match && (existing === undefined || existing.score < match.score)) {
          bestById.set(command.id, { command, ...match });
        }
      }
      continue;
    }
    if (!acceptsInput(command, kinds)) {
      continue;
    }
    const match = query.text ? matchPrepared(prepareCommand(command), query) : null;
    const score = query.text
      ? (match?.score ?? null)
      : (command.accepts?.length ?? 0) > 0 && kinds.size > 0
        ? 840
        : null;
    if (score === null) {
      continue;
    }
    if (query.text.length === 0 && kinds.size === 0) {
      continue;
    }
    const candidate = { command, score, highlight: match?.highlight };
    const existing = bestById.get(command.id);
    if (existing === undefined || existing.score < candidate.score) {
      bestById.set(command.id, candidate);
    }
  }

  for (const candidate of matchCommandContents(commands, rawQuery, capsule)) {
    const existing = bestById.get(candidate.command.id);
    if (existing === undefined || existing.score < candidate.score) {
      bestById.set(candidate.command.id, candidate);
    }
  }

  return [...bestById.values()].sort((left, right) => {
    if (right.score !== left.score) {
      return right.score - left.score;
    }
    return left.command.name.localeCompare(right.command.name, "zh-CN");
  });
}

/** 只有确认后才构造调用参数；完整 query 与胶囊顺序不做规范化。 */
export function buildCommandInvocation(
  command: CommandDescriptor,
  rawQuery: string,
  capsule: InputCapsule,
): CommandInvocation {
  return {
    commandId: command.id,
    query: rawQuery,
    input: capsule,
  };
}
