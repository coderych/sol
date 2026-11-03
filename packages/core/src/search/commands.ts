import { pinyin } from "pinyin-pro";
import type {
  CommandCandidate,
  CommandDescriptor,
  CommandInvocation,
  InputCapsule,
  InputKind,
} from "../contracts";
import { normalizeQuery } from "./normalize";

const INITIALS_CACHE = new Map<string, string>();

/** 命令关键词的中文/混合文本首字母，例如“切换展示模式” → “qhzs”。 */
function initialsOf(text: string): string {
  const cached = INITIALS_CACHE.get(text);
  if (cached !== undefined) {
    return cached;
  }
  const parts = pinyin(text, {
    pattern: "first",
    toneType: "none",
    type: "array",
    nonZh: "consecutive",
  });
  const initials = parts.join("").replace(/\s+/g, "").toLocaleLowerCase();
  INITIALS_CACHE.set(text, initials);
  return initials;
}

/** 胶囊底层类型只用于匹配与路由，摘要展示不影响这里。 */
export function capsuleKinds(capsule: InputCapsule | null): Set<InputKind> {
  const kinds = new Set<InputKind>();
  for (const item of capsule?.items ?? []) {
    if (item.kind === "text") {
      kinds.add("text");
    } else if (item.kind === "image") {
      kinds.add("image");
    } else {
      kinds.add("files");
    }
  }
  return kinds;
}

function keywordScore(command: CommandDescriptor, query: string): number | null {
  if (query.length === 0) {
    return 0;
  }
  let best: number | null = null;
  for (const keyword of command.keywords) {
    const normalized = normalizeQuery(keyword);
    if (normalized === query) {
      return 1000;
    }
    if (normalized.startsWith(query)) {
      best = Math.max(best ?? 0, 900);
    } else if (normalized.includes(query)) {
      best = Math.max(best ?? 0, 700);
    }
    const initials = initialsOf(keyword);
    if (initials.length > 0) {
      if (initials === query) {
        return 980;
      }
      if (initials.startsWith(query)) {
        best = Math.max(best ?? 0, 860);
      } else if (initials.includes(query)) {
        best = Math.max(best ?? 0, 620);
      }
    }
  }
  return best;
}

function acceptsInput(command: CommandDescriptor, kinds: Set<InputKind>): boolean {
  return command.accepts.length === 0 || command.accepts.some((kind) => kinds.has(kind));
}

/**
 * 关键词与内容类型共同筛选命令候选；只返回元数据，不调用任何 handler。
 * 查询为空时允许按胶囊类型产生候选，供“内容类型命令”入口使用。
 */
export function matchCommands(
  commands: readonly CommandDescriptor[],
  rawQuery: string,
  capsule: InputCapsule | null,
): CommandCandidate[] {
  const query = normalizeQuery(rawQuery);
  const kinds = capsuleKinds(capsule);
  const bestById = new Map<string, CommandCandidate>();

  for (const command of commands) {
    // 插件内容规则由 Rust 匹配，不能仅凭胶囊类型绕过正则或长度条件。
    if (command.pluginId && query.length === 0) continue;
    if (!acceptsInput(command, kinds)) {
      continue;
    }
    const score = keywordScore(command, query);
    if (score === null) {
      continue;
    }
    if (query.length === 0 && kinds.size === 0) {
      continue;
    }
    const candidate = { command, score: score + (kinds.size > 0 ? 100 : 0) };
    const existing = bestById.get(command.id);
    if (existing === undefined || existing.score < candidate.score) {
      bestById.set(command.id, candidate);
    }
  }

  return [...bestById.values()].sort((left, right) => {
    if (right.score !== left.score) {
      return right.score - left.score;
    }
    return left.command.name.localeCompare(right.command.name, "zh-Hans-CN");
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
