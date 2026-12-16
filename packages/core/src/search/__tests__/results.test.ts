import { describe, expect, it } from "vite-plus/test";
import type { AppEntry, FileSearchHit, UsageRecord, SearchResult } from "../../contracts";
import {
  bestMatches,
  groupResults,
  resolveTabCompletion,
  searchColumnar,
  usageBoost,
  rankResults,
} from "../results";
import type { ColumnarSearchInput } from "../results";

const APPS: AppEntry[] = [
  {
    id: "app-1",
    name: "Visual Studio Code",
    target: "C:\\Apps\\Code.exe",
    args: "",
    workingDir: null,
    iconTarget: null,
    source: "start-menu",
  },
  {
    id: "app-2",
    name: "Settings",
    target: "C:\\Apps\\Settings.exe",
    args: "",
    workingDir: null,
    iconTarget: null,
    source: "start-menu",
  },
];

const FILES: FileSearchHit[] = [
  {
    path: "C:\\Users\\Alice\\Desktop\\code-notes.md",
    name: "code-notes.md",
    isDirectory: false,
    parent: "C:\\Users\\Alice\\Desktop",
  },
];

const USAGE: UsageRecord[] = [
  {
    key: "app:c:\\apps\\settings.exe\u0000",
    kind: "app",
    title: "Settings",
    target: "C:\\Apps\\Settings.exe",
    useCount: 12,
    lastUsedAt: Date.now(),
  },
];

function baseInput(partial: Partial<ColumnarSearchInput> = {}): ColumnarSearchInput {
  return {
    query: "code",
    apps: APPS,
    files: FILES,
    commands: [],
    usage: USAGE,
    capsule: null,
    limit: 20,
    now: Date.now(),
    ...partial,
  };
}

describe("searchColumnar", () => {
  it("空查询只返回最近使用并解析当前应用 id", () => {
    const outcome = searchColumnar(baseInput({ query: "", files: [] }));
    expect(outcome.recentOnly).toBe(true);
    expect(outcome.results).toHaveLength(1);
    expect(outcome.results[0]?.title).toBe("Settings");
    expect(outcome.results[0]?.appId).toBe("app-2");
    expect(outcome.groups[0]?.id).toBe("recent");
  });

  it.each(["--profile Work", "--profile work"])("最近使用保留启动参数大小写：%s", (args) => {
    const apps = [
      { ...APPS[0]!, id: "upper", args: "--profile Work" },
      { ...APPS[0]!, id: "lower", args: "--profile work" },
    ];
    const outcome = searchColumnar(
      baseInput({
        query: "",
        apps,
        files: [],
        usage: [
          {
            ...USAGE[0]!,
            target: apps[0]!.target,
            key: `app:${apps[0]!.target.toLowerCase()}\u0000${args}`,
          },
        ],
      }),
    );
    expect(outcome.results[0]?.appId).toBe(args === "--profile Work" ? "upper" : "lower");
  });

  it("使用记录影响同分排序但不会压过更强的文本命中", () => {
    const outcome = searchColumnar(baseInput());
    expect(outcome.results.map((item) => item.title)).toEqual([
      "code-notes.md",
      "Visual Studio Code",
    ]);
  });

  it("best matches include multiple strong candidates without removing source results", () => {
    const outcome = searchColumnar(baseInput());
    const best = bestMatches(outcome.results);
    expect(best.map((result) => result.title)).toEqual(["code-notes.md", "Visual Studio Code"]);
    expect(outcome.groups.flatMap((group) => group.results)).toEqual(expect.arrayContaining(best));
  });

  it("best matches exclude weak hits and results far behind the leader without a count cap", () => {
    const result = searchColumnar(baseInput()).results[0]!;
    expect(bestMatches([{ ...result, score: 899, baseScore: 699 }])).toEqual([]);
    expect(
      bestMatches(
        [1000, 840, 839].map((score, index) => ({
          ...result,
          id: String(index),
          score,
          baseScore: score,
        })),
      ),
    ).toHaveLength(2);
    expect(
      bestMatches(
        Array.from({ length: 8 }, (_, index) => ({
          ...result,
          id: String(index),
          score: 900,
          baseScore: 900,
        })),
      ),
    ).toHaveLength(8);
  });

  it("file name relevance outranks path-only matches even with usage history", () => {
    const strong = { ...FILES[0]!, name: "code.md", path: "C:\\code.md" };
    const weak = { ...FILES[0]!, name: "notes.md" };
    const outcome = searchColumnar(
      baseInput({
        apps: [],
        files: [weak, strong],
        usage: [
          {
            key: "file:" + weak.path.toLowerCase(),
            kind: "file",
            title: weak.name,
            target: weak.path,
            useCount: 10000,
            lastUsedAt: Date.now(),
          },
        ],
      }),
    );
    expect(outcome.results[0]!.title).toBe("code.md");
    expect(bestMatches(outcome.results).map((result) => result.title)).toEqual(["code.md"]);
  });

  it("同一目标去重且分组顺序稳定", () => {
    const duplicate: AppEntry = { ...APPS[0]!, id: "app-1-dup" };
    const outcome = searchColumnar(baseInput({ apps: [APPS[0]!, duplicate] }));
    expect(outcome.results.filter((item) => item.kind === "app")).toHaveLength(1);
    expect(outcome.groups.map((group) => group.id)).toEqual(["apps", "files"]);
    expect(groupResults(outcome.results).flatMap((group) => group.results)).toHaveLength(
      outcome.results.length,
    );
  });

  it("最近使用加权随次数增长并随时间衰减", () => {
    const now = Date.now();
    const frequent = usageBoost(
      { key: "x", kind: "app", title: "x", target: "x", useCount: 64, lastUsedAt: now },
      now,
    );
    const stale = usageBoost(
      {
        key: "y",
        kind: "app",
        title: "y",
        target: "y",
        useCount: 64,
        lastUsedAt: now - 60 * 24 * 60 * 60 * 1000,
      },
      now,
    );
    expect(frequent).toBeGreaterThan(stale);
  });
});

describe("resolveTabCompletion", () => {
  it("keeps host content matches for an empty query with pasted input", () => {
    const matched = {
      id: "sol:ip",
      name: "识别 IP 地址",
      accepts: ["text" as const],
    };
    const rejected = { ...matched, id: "sol:order", name: "识别订单号", accepts: [] };
    const result = searchColumnar(
      baseInput({
        query: "",
        files: [],
        commands: [matched, rejected],
        capsule: { revision: 1, items: [{ id: "t", kind: "text", text: "192.168.1.1" }] },
        extraCommands: [{ command: matched, score: 720 }],
        showRecent: false,
      }),
    );
    expect(result.recentOnly).toBe(false);
    expect(result.results.map((item) => item.commandId)).toEqual(["sol:ip"]);
  });
  it("唯一前缀补全生效", () => {
    expect(resolveTabCompletion("set", ["settings", "search"])).toBe("settings");
  });

  it("多候选与裸数字/IP 不补全", () => {
    expect(resolveTabCompletion("s", ["settings", "search"])).toBeNull();
    expect(resolveTabCompletion("192.168", ["192.168.1.1"])).toBeNull();
    expect(resolveTabCompletion("123", ["1234"])).toBeNull();
  });
});

it("高亮保留胜出关键词原文，拼音和路径不伪造名称命中", () => {
  const base = {
    now: 1000,
    apps: [],
    files: [],
    commands: [
      {
        id: "sol:config",
        name: "配置目录",
        matches: [
          { type: "keyword" as const, value: "配置目录", mode: "fuzzy" as const },
          { type: "keyword" as const, value: "Ｃｈｒｏｍｅ", mode: "fuzzy" as const },
        ],
        accepts: [],
      },
    ],
    usage: [],
    capsule: null,
    limit: 20,
  };
  const result = searchColumnar({ ...base, query: "chrome" }).results[0]!;
  expect(result.baseScore).toBe(880);
  expect(result.highlight).toEqual({ field: "keyword", text: "Ｃｈｒｏｍｅ", kind: "exact" });
  const pinyin = searchColumnar({ ...base, query: "pzml" }).results[0]!;
  expect(pinyin.highlight).toBeUndefined();
});

it("最近使用解析完整启动参数，并采用当前宿主命令名称", () => {
  const apps = [
    { ...APPS[0]!, id: "first", args: "--first" },
    { ...APPS[0]!, id: "second", args: "--second" },
  ];
  const usage = [
    {
      key: "app:" + apps[1]!.target.toLowerCase() + "\u0000--second",
      kind: "app" as const,
      target: apps[1]!.target,
      title: "旧名称",
      useCount: 1,
      lastUsedAt: 2,
    },
    {
      key: "command:sol:about",
      kind: "command" as const,
      target: "sol:about",
      title: "sol:about",
      useCount: 1,
      lastUsedAt: 1,
    },
  ];
  const outcome = searchColumnar({
    query: "",
    now: 1000,
    apps,
    files: [],
    commands: [{ id: "sol:about", name: "关于 Sol", accepts: [] }],
    usage,
    capsule: null,
    limit: 20,
  });
  expect(outcome.results[0]!.appId).toBe("second");
  expect(outcome.results[1]!.title).toBe("关于 Sol");
});

it("逐候选去重截取与全量去重排序等价，迟到强副本可替换已选项", () => {
  const results: SearchResult[] = Array.from({ length: 5000 }, (_, index) => ({
    id: String(index % 93),
    kind: "app",
    title: "条目 " + (index % 97),
    subtitle: null,
    target: "target",
    section: "apps",
    baseScore: 300 + ((index * 37) % 701),
    score: 300 + ((index * 37) % 701) + (index % 201),
    useCount: 0,
    lastUsedAt: null,
    appId: "app",
    commandId: null,
  }));
  const all = rankResults(results);
  for (const limit of [1, 2, 20, 100]) {
    expect(rankResults(results, limit)).toEqual(all.slice(0, limit));
    expect(rankResults(results.toReversed(), limit)).toEqual(
      rankResults(results.toReversed()).slice(0, limit),
    );
  }
});
