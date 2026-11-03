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
  commands: [{ id: "sol:chrome", name: "浏览器", keywords: ["chrome"], accepts: [] }],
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

  it("禁用来源同时过滤候选和历史，固定时间保证加权可重复", () => {
    const input = { ...snapshot, showHostCommands: false };
    expect(searchColumnar(input).results.some((result) => result.kind === "command")).toBe(false);
    expect(searchColumnar({ ...input, query: "" }).results).toEqual([]);
    expect(searchColumnar({ ...snapshot, query: "", showRecent: false }).results).toEqual([]);
    expect(searchColumnar(snapshot)).toEqual(searchColumnar(snapshot));
  });
});
