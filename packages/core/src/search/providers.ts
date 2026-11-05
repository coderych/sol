import type {
  AppEntry,
  CommandCandidate,
  CommandDescriptor,
  FileSearchHit,
  SearchProvider,
  SearchRequest,
  SearchResult,
  UsageRecord,
} from "../contracts";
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
  now: number;
}

/** 四个 M1 来源共用匹配和投影，索引仍由 Rust 更新。 */
export function createLocalSearchProviders(snapshot: LocalSearchSnapshot): SearchProvider[] {
  const usage = new Map(snapshot.usage.map((record) => [record.key, record]));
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
        if (request.signal.aborted || snapshot.showHostCommands === false) return;
        const candidates = matchCommands(snapshot.commands, request.query, request.input);
        for (const candidate of [...candidates, ...(snapshot.extraCommands ?? [])]) {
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
        const records = snapshot.usage.filter(
          (record) => snapshot.showHostCommands !== false || record.kind !== "command",
        );
        for (const result of recentResults(records, Infinity, snapshot.apps, snapshot.commands)) {
          if (request.signal.aborted) return;
          yield result;
        }
      },
    },
  ];
}
