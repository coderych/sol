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
import { matchCommands } from "./commands";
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
  preferredTextSearchCommandId?: string | null;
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
          const result = commandToResult(candidate, usage, snapshot.now);
          if (
            candidate.command.id === snapshot.preferredTextSearchCommandId &&
            candidate.command.role === "text-search" &&
            (request.query.trim() ||
              request.input?.items.some((item) => item.kind === "text" && item.text.trim()))
          )
            result.preferred = true;
          yield result;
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
        const records = snapshot.usage.filter(
          (record) =>
            (record.kind !== "command" ||
              !isPluginCommandId(record.target) ||
              commands.some((command) => command.id === record.target)) &&
            (snapshot.showHostCommands !== false ||
              record.kind !== "command" ||
              commands.some((command) => command.pluginId && command.id === record.target)),
        );
        for (const result of recentResults(records, Infinity, snapshot.apps, commands)) {
          if (request.signal.aborted) return;
          yield result;
        }
      },
    },
  ];
}
