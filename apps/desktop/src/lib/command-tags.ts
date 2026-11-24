import type { CommandMatchRule } from "@sol/core";

/** 指令常同时声明 prefix 与 fuzzy 规则，展示层按值合并，避免出现重复标签。 */
export function uniqueCommandMatches(
  matches: readonly CommandMatchRule[] | undefined,
): CommandMatchRule[] {
  const seen = new Set<string>();
  const result: CommandMatchRule[] = [];
  for (const match of matches ?? []) {
    const key = match.type === "keyword" ? `keyword\u0000${match.value}` : match.type;
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(match);
  }
  return result;
}
