import { describe, expect, it, vi } from "vite-plus/test";
import {
  createLocalSearchProviders,
  searchColumnar,
  searchProviders,
  type ColumnarSearchInput,
  type SearchProvider,
  type SearchRequest,
  type SearchResult,
} from "../../index";

const snapshot: ColumnarSearchInput = {
  query: "chrome",
  capsule: null,
  requestId: 7,
  now: 1000,
  limit: 20,
  apps: [
    {
      id: "chrome",
      name: "Chrome",
      target: "Chrome.exe",
      args: "",
      workingDir: null,
      iconTarget: null,
      source: "start-menu",
    },
  ],
  files: [{ path: "chrome.txt", name: "chrome.txt", parent: "", isDirectory: false }],
  commands: [
    {
      id: "sol:chrome",
      name: "浏览器",
      matches: [{ type: "keyword", value: "chrome", mode: "fuzzy" }],
      accepts: [],
    },
  ],
  usage: [
    {
      key: "command:sol:chrome",
      kind: "command",
      title: "浏览器",
      target: "sol:chrome",
      useCount: 1,
      lastUsedAt: 1000,
    },
  ],
};

describe("公共 Provider 管线", () => {
  it.each([
    { id: "sol:open-url", name: "打开链接", keyword: "open url" },
    { id: "sol:open-path", name: "打开文件或目录", keyword: "open path" },
    { id: "sol:open-file", name: "打开文件", keyword: "open file" },
    { id: "sol:open-directory", name: "打开文件夹", keyword: "open folder" },
    { id: "sol:reveal-path", name: "显示路径", keyword: "reveal" },
    { id: "sol:copy-path", name: "复制路径", keyword: "copy path" },
    { id: "sol:copy-text", name: "复制文本", keyword: "copy" },
  ])("内容操作 $name 不通过名称或关键词产生候选", ({ id, name, keyword }) => {
    const command = {
      id,
      name,
      matches: [{ type: "file" as const }],
    };
    for (const query of [name, keyword]) {
      expect(
        searchColumnar({
          ...snapshot,
          query,
          apps: [],
          files: [],
          commands: [command],
          usage: [],
        }).results,
      ).toEqual([]);
    }
  });

  it("匹配规则由 matches 声明决定，不对宿主命令 ID 特判", () => {
    const commands = [
      {
        id: "sol:open-url",
        name: "自定义名称",
        matches: [{ type: "keyword" as const, value: "custom", mode: "fuzzy" as const }],
      },
      {
        id: "plugin:content",
        name: "custom",
        matches: [{ type: "text" as const, format: "url" as const }],
      },
    ];
    const input = { ...snapshot, apps: [], files: [], usage: [], commands };
    expect(
      searchColumnar({ ...input, query: "custom" }).results.map((row) => row.commandId),
    ).toEqual(["sol:open-url"]);
    expect(
      searchColumnar({ ...input, query: "https://example.com" }).results.map(
        (row) => row.commandId,
      ),
    ).toEqual(["plugin:content"]);
  });

  it("四个来源产出稳定目标，统一排序且最近使用只参与空查询", () => {
    const providers = createLocalSearchProviders(snapshot);
    expect(providers.map((provider) => provider.id)).toEqual([
      "apps",
      "files",
      "commands",
      "recent",
    ]);
    const request: SearchRequest = {
      query: snapshot.query,
      input: null,
      requestId: 7,
      signal: new AbortController().signal,
    };
    const outcome = searchProviders(request, providers, 20);
    expect(outcome).toEqual(searchColumnar(snapshot));
    expect(outcome.results.map((result) => result.baseScore)).toEqual([1000, 1000, 880]);
    expect(outcome.results.every((result) => result.section !== "recent")).toBe(true);
    const recent = searchProviders({ ...request, query: "" }, providers, 20);
    expect(recent.results[0]?.id).toBe("command:sol:chrome");
    expect(recent.recentOnly).toBe(true);
  });

  it("完整原文、输入、请求号与取消信号传入数据源", () => {
    const request: SearchRequest = {
      query: " Ｃafé  ",
      input: { revision: 1, items: [{ kind: "text", id: "text", text: "原始\n文本" }] },
      requestId: 19,
      signal: new AbortController().signal,
    };
    const search = vi.fn(() => []);
    expect(searchProviders(request, [{ id: "commands", search }], 20).requestId).toBe(19);
    expect(search).toHaveBeenCalledWith(request);
  });

  it("有胶囊时走搜索来源，不调用最近使用来源；清除后恢复", () => {
    const search = vi.fn(() => []);
    const recent = vi.fn(() => []);
    const providers: SearchProvider[] = [
      { id: "commands", search },
      { id: "recent", search: recent },
    ];
    const request: SearchRequest = {
      query: "",
      input: {
        revision: 1,
        items: [{ kind: "image", id: "image", path: "C:/image.png", width: 10, height: 10 }],
      },
      requestId: 20,
      signal: new AbortController().signal,
    };
    const outcome = searchProviders(request, providers, 20);
    expect(search).toHaveBeenCalledWith(request);
    expect(recent).not.toHaveBeenCalled();
    expect(outcome.recentOnly).toBe(false);
    expect(outcome.results).toEqual([]);

    const empty = { ...request, input: null };
    expect(searchProviders(empty, providers, 20).recentOnly).toBe(true);
    expect(recent).toHaveBeenCalledWith(empty);
  });

  it.each(["image", "files"] as const)("空查询按 %s 胶囊匹配声明的命令", (kind) => {
    const command = { id: "process-input", name: "处理内容", accepts: [kind] };
    const capsule: NonNullable<ColumnarSearchInput["capsule"]> = {
      revision: 1,
      items: [
        kind === "image"
          ? { kind, id: "image", path: "C:/image.png", width: 10, height: 10 }
          : { kind, id: "files", paths: ["C:/notes.txt"], tokens: ["path-token"] },
      ],
    };
    const outcome = searchColumnar({
      ...snapshot,
      query: "",
      capsule,
      commands: [command, ...snapshot.commands],
      showRecent: true,
    });
    expect(outcome.results.map((result) => result.commandId)).toEqual([command.id]);
    expect(outcome.recentOnly).toBe(false);
    expect(searchColumnar({ ...snapshot, query: "", capsule }).results).toEqual([]);
    expect(
      searchColumnar({ ...snapshot, query: "", capsule: null }).results.map((result) => result.id),
    ).toEqual(["command:sol:chrome"]);
  });

  it("开始前取消不调用来源，扫描中取消丢弃所有部分结果", () => {
    const controller = new AbortController();
    const request: SearchRequest = {
      query: "chrome",
      input: null,
      requestId: 3,
      signal: controller.signal,
    };
    const first = searchColumnar(snapshot).results[0] as SearchResult;
    const provider: SearchProvider = {
      id: "apps",
      *search() {
        yield first;
        controller.abort();
        yield { ...first, id: "late" };
      },
    };
    const outcome = searchProviders(request, [provider], 20);
    expect(outcome.cancelled).toBe(true);
    expect(outcome.results).toEqual([]);
    expect(outcome.groups).toEqual([]);
    const search = vi.fn(() => []);
    expect(searchProviders(request, [{ id: "files", search }], 20).cancelled).toBe(true);
    expect(search).not.toHaveBeenCalled();
  });

  it("最近使用排除依赖输入内容的命令，可独立打开的面板保留", () => {
    const commands: ColumnarSearchInput["commands"] = [
      {
        id: "sol:copy-text",
        name: "复制文本",
        matches: [{ type: "text", minLength: 1 }],
      },
      {
        id: "sol:open-url",
        name: "打开链接",
        matches: [{ type: "text", format: "url" }],
      },
      {
        id: "sol:open-file",
        name: "打开文件",
        matches: [{ type: "file" }],
      },
      {
        id: "com.sol.search:google",
        pluginId: "com.sol.search",
        name: "使用 Google 搜索",
        type: "script",
        matches: [{ type: "text", minLength: 1 }],
      },
      {
        id: "com.sol.orders:lookup",
        pluginId: "com.sol.orders",
        name: "订单号查询",
        type: "script",
        matches: [{ type: "keyword", value: "^order-\\d+$", mode: "regexp" }],
      },
      {
        id: "com.sol.translate:translate",
        pluginId: "com.sol.translate",
        name: "翻译",
        type: "ui",
        matches: [
          { type: "text", minLength: 1 },
          { type: "keyword", value: "翻译", mode: "fuzzy" },
        ],
      },
      {
        id: "com.sol.clipboard:history",
        pluginId: "com.sol.clipboard",
        name: "剪贴板历史",
        type: "ui",
        matches: [{ type: "keyword", value: "剪贴板", mode: "prefix" }],
      },
    ];
    const usage = commands.map((command, index) => ({
      key: `command:${command.id}`,
      kind: "command" as const,
      title: command.name,
      target: command.id,
      useCount: 1,
      lastUsedAt: 1000 + index,
    }));
    const outcome = searchColumnar({
      ...snapshot,
      query: "",
      apps: [],
      files: [],
      commands,
      usage,
    });
    expect(outcome.results.map((result) => result.commandId)).toEqual([
      "com.sol.clipboard:history",
      "com.sol.translate:translate",
    ]);
  });

  it("禁用来源同时过滤候选和历史，固定时间保证加权可重复", () => {
    const input = { ...snapshot, showHostCommands: false };
    expect(searchColumnar(input).results.some((result) => result.kind === "command")).toBe(false);
    expect(searchColumnar({ ...input, query: "" }).results).toEqual([]);
    expect(searchColumnar({ ...snapshot, query: "", showRecent: false }).results).toEqual([]);
    expect(searchColumnar(snapshot)).toEqual(searchColumnar(snapshot));
  });
});
