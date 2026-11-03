import type {
  CommandCandidate,
  CommandDescriptor,
  CommandInvocation,
  InputCapsule,
  InputKind,
} from "../contracts";
import { matchPrepared, prepareCommand, prepareQuery } from "./matching";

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
  const query = prepareQuery(rawQuery);
  const kinds = capsuleKinds(capsule);
  const bestById = new Map<string, CommandCandidate>();

  for (const command of commands) {
    if (!acceptsInput(command, kinds)) {
      continue;
    }
    const match = query.text ? matchPrepared(prepareCommand(command), query) : null;
    const score = query.text
      ? (match?.score ?? null)
      : command.accepts.length > 0 && kinds.size > 0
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
