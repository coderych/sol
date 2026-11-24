import type {
  AppEntry,
  CommandCandidate,
  CommandDescriptor,
  FileSearchHit,
  SearchProvider,
  SearchRequest,
  SearchResult,
  UsageRecord,
  CommandPreference,
} from "../contracts";
import { isPluginCommandId } from "../schemas";
import { matchPrepared, prepareApp, prepareQuery } from "./matching";
import { commandNeedsInput, matchCommands } from "./commands";
import { appToResult, commandToResult, fileToResult, recentResults } from "./projection";

/** 已加载的事实源快照；now 由宿主页面在查询开始时捕获。 */
export interface LocalSearchSnapshot {
  apps: readonly AppEntry[];
  files: readonly FileSearchHit[];
  commands: readonly CommandDescriptor[];
  usage: readonly UsageRecord[];
  extraCommands?: readonly CommandCandidate[];
  showRecent?: boolean;
  showHostCommands?: boolean;
  commandPreferences?: Readonly<Record<string, CommandPreference>>;
  now: number;
}

/** 四个 M1 来源共用匹配和投影，索引仍由 Rust 更新。 */
export function createLocalSearchProviders(snapshot: LocalSearchSnapshot): SearchProvider[] {
  const usage = new Map(snapshot.usage.map((record) => [record.key, record]));
  const commands = snapshot.commands.filter(
    (command) => snapshot.commandPreferences?.[command.id]?.enabled !== false,
  );
  return [
    {
      id: "apps",
      *search(request: SearchRequest): Generator<SearchResult> {
        const query = prepareQuery(request.query);
        if (!query.text) return;
        for (const app of snapshot.apps) {
          if (request.signal.aborted) return;
          const match = matchPrepared(prepareApp(app), query);
          if (match) yield appToResult({ app, ...match }, usage, snapshot.now);
        }
      },
    },
    {
      id: "files",
      *search(request: SearchRequest): Generator<SearchResult> {
        const query = prepareQuery(request.query);
        if (!query.text) return;
        for (const file of snapshot.files) {
          if (request.signal.aborted) return;
          const result = fileToResult(file, usage, snapshot.now, query);
          if (result) yield result;
        }
      },
    },
    {
      id: "commands",
      *search(request: SearchRequest): Generator<SearchResult> {
        if (request.signal.aborted) return;
        const candidates = matchCommands(commands, request.query, request.input);
        for (const candidate of [...candidates, ...(snapshot.extraCommands ?? [])]) {
          if (snapshot.commandPreferences?.[candidate.command.id]?.enabled === false) continue;
          if (snapshot.showHostCommands === false && !candidate.command.pluginId) continue;
          if (request.signal.aborted) return;
          yield commandToResult(candidate, usage, snapshot.now);
        }
      },
    },
    {
      id: "recent",
      *search(request: SearchRequest): Generator<SearchResult> {
        if (
          request.signal.aborted ||
          request.query.trim() ||
          request.input?.items.length ||
          snapshot.showRecent === false
        )
          return;
        const commandById = new Map(commands.map((command) => [command.id, command]));
        const records = snapshot.usage.filter((record) => {
          if (record.kind !== "command") return true;
          const command = commandById.get(record.target);
          if (isPluginCommandId(record.target) && !command) return false;
          if (command && commandNeedsInput(command)) return false;
          return snapshot.showHostCommands !== false || Boolean(command?.pluginId);
        });
        for (const result of recentResults(records, Infinity, snapshot.apps, commands)) {
          if (request.signal.aborted) return;
          yield result;
        }
      },
    },
  ];
}
