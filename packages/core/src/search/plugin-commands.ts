import type {
  CommandCandidate,
  CommandDescriptor,
  InputKind,
  PluginCommandInfo,
  PluginMatchHit,
} from "../contracts";

const MATCH_ACCEPTS: Record<string, InputKind> = {
  text: "text",
  image: "image",
  file: "files",
  folder: "files",
};

/** 内容规则只决定候选接受哪些输入类型；匹配本身由宿主执行。 */
export function pluginAccepts(command: PluginCommandInfo): InputKind[] {
  const accepts = new Set<InputKind>();
  for (const rule of command.matches) {
    const kind = MATCH_ACCEPTS[rule.type];
    if (kind) {
      accepts.add(kind);
    }
  }
  return [...accepts];
}

/** 关键词展开为补全候选；regexp 不进入 JS 执行路径。 */
export function pluginCommandDescriptor(command: PluginCommandInfo): CommandDescriptor {
  return {
    id: command.id,
    name: command.name,
    keywords: command.keywords
      .filter((keyword) => keyword.type !== "regexp")
      .map((keyword) => keyword.name),
    accepts: pluginAccepts(command),
    pluginId: command.pluginId,
    iconUrl: command.iconUrl,
    commandType: command.type,
  };
}

export function pluginCommandDescriptors(
  commands: readonly PluginCommandInfo[],
): CommandDescriptor[] {
  return commands.filter((command) => command.enabled).map(pluginCommandDescriptor);
}

/** 将宿主匹配结果转换为核心候选；未知命令直接丢弃。 */
export function pluginMatchCandidates(
  commands: readonly PluginCommandInfo[],
  hits: readonly PluginMatchHit[],
): CommandCandidate[] {
  const byId = new Map(commands.map((command) => [command.id, command]));
  return hits.flatMap((hit) => {
    const command = byId.get(hit.commandId);
    if (!command || !command.enabled) {
      return [];
    }
    return [{ command: pluginCommandDescriptor(command), score: hit.score }];
  });
}
