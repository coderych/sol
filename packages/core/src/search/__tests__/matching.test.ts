import { describe, expect, it } from "vite-plus/test";
import {
  appResultKey,
  bestMatches,
  isLiteralQuery,
  matchApplication,
  prepareSearchIndex,
  searchColumnar,
  usageBoost,
} from "../index";
import type { AppEntry, FileSearchHit } from "../../contracts";

function app(name: string, id = name): AppEntry {
  return {
    id,
    name,
    target: `C:\\Apps\\${id}.exe`,
    args: "",
    workingDir: null,
    iconTarget: null,
    source: "start-menu",
  };
}

function search(apps: AppEntry[], files: FileSearchHit[] = []) {
  return {
    apps,
    files,
    query: "chrome",
    commands: [],
    usage: [],
    capsule: null,
    limit: 100,
    now: 1000,
  };
}

describe("文档评分矩阵", () => {
  it("严格复现 chrome 的跨来源示例", () => {
    const outcome = searchColumnar({
      ...search(
        [app("Chrome"), app("Chrome Canary"), app("Google Chrome")],
        [
          {
            path: "C:\\my-Chrome-notes.txt",
            name: "my-Chrome-notes.txt",
            parent: "C:\\",
            isDirectory: false,
          },
        ],
      ),
      commands: [
        {
          id: "sol:chrome",
          name: "打开浏览器",
          matches: [{ type: "keyword", value: "chrome", mode: "fuzzy" }],
          accepts: [],
        },
      ],
    });
    expect(outcome.results.map((result) => [result.title, result.baseScore])).toEqual([
      ["Chrome", 1000],
      ["Chrome Canary", 887],
      ["打开浏览器", 880],
      ["Google Chrome", 814],
      ["my-Chrome-notes.txt", 722],
    ]);
  });

  it("规范化去变音并支持紧凑匹配、全拼和首字母", () => {
    expect(matchApplication(app("Ｃafé"), "cafe")?.score).toBe(1000);
    expect(matchApplication(app("Visual Studio Code"), "visualstudiocode")?.score).toBe(700);
    expect(matchApplication(app("微信"), "weixin")?.score).toBe(830);
    expect(matchApplication(app("微信"), "wx")?.score).toBe(830);
    expect(matchApplication(app("微信"), "wei")?.score).toBe(784);
  });

  it("模糊间隙与连续奖励按整数计算，路径只兜底", () => {
    expect(matchApplication(app("abcdef"), "abdf")?.score).toBe(580);
    expect(matchApplication(app("Notes", "chrome"), "chrome")?.score).toBe(300);
    expect(matchApplication(app("Chrome", "chrome"), "chrome")?.score).toBe(1000);
  });

  it.each(["123", "1.2.3", "192.168.1.1", "::1", "2001:db8::1"])("%s 不参与模糊", (query) => {
    expect(isLiteralQuery(query)).toBe(true);
    expect(matchApplication(app(Array.from(query).join("x"), "other"), query)).toBeNull();
  });

  it("强匹配不会被弱匹配的使用加权超越，最佳匹配不受使用加权影响", () => {
    const strong = app("Chrome");
    const weaker = app("Chrome Canary");
    const outcome = searchColumnar({
      ...search([weaker, strong]),
      usage: [
        {
          key: appResultKey(weaker.target),
          kind: "app",
          title: weaker.name,
          target: weaker.target,
          useCount: 100000,
          lastUsedAt: 1000,
        },
      ],
    });
    expect(outcome.results[0]?.title).toBe("Chrome");
    expect(outcome.results[1]?.score).toBe(1087);
    expect(bestMatches(outcome.results)).toHaveLength(2);
    expect(
      usageBoost(
        { key: "x", kind: "app", title: "x", target: "x", useCount: 2, lastUsedAt: 1000 },
        1000,
      ),
    ).toBe(128);
  });

  it("先全量加权再截断，不丢掉同层后排的常用项", () => {
    const apps = Array.from({ length: 30 }, (_, index) =>
      app(`Chrome ${index.toString().padStart(2, "0")}`),
    );
    const favorite = apps.at(-1)!;
    const outcome = searchColumnar({
      ...search(apps),
      limit: 1,
      usage: [
        {
          key: appResultKey(favorite.target),
          kind: "app",
          title: favorite.name,
          target: favorite.target,
          useCount: 10,
          lastUsedAt: 1000,
        },
      ],
    });
    expect(outcome.results[0]?.title).toBe(favorite.name);
  });

  it("最近使用先时间后次数，隐藏宿主命令也隐藏其历史", () => {
    const outcome = searchColumnar({
      ...search([]),
      query: "",
      showHostCommands: false,
      usage: [
        {
          key: "command:sol:settings",
          kind: "command",
          title: "设置",
          target: "sol:settings",
          useCount: 100,
          lastUsedAt: 300,
        },
        { key: "file:a", kind: "file", title: "a", target: "a", useCount: 2, lastUsedAt: 100 },
        { key: "file:b", kind: "file", title: "b", target: "b", useCount: 3, lastUsedAt: 100 },
      ],
    });
    expect(outcome.results.map((result) => result.title)).toEqual(["b", "a"]);
  });

  it("相同输入按稳定 ID 得到固定顺序", () => {
    const apps = [app("Chrome", "b"), app("Chrome", "a")];
    expect(searchColumnar(search(apps)).results.map((result) => result.appId)).toEqual(["a", "b"]);
    expect(
      searchColumnar(search([...apps].reverse())).results.map((result) => result.appId),
    ).toEqual(["a", "b"]);
  });

  it("5 万条预计算索引可完整查询，不按时间预算丢失候选", () => {
    const apps = Array.from({ length: 50000 }, (_, index) =>
      app(`Application ${index}`, String(index)),
    );
    apps[49999] = app("Chrome");
    prepareSearchIndex(apps, [], []);
    expect(searchColumnar(search(apps)).results[0]?.title).toBe("Chrome");
  });
});
