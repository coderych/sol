import { describe, expect, it } from "vite-plus/test";
import type { AppEntry } from "../../contracts";
import { matchApplication, normalizeQuery, searchApps } from "../index";

function app(id: string, name: string, target: string, args = ""): AppEntry {
  return {
    id,
    name,
    target,
    args,
    workingDir: null,
    iconTarget: target,
    source: "start-menu",
  };
}

const apps: AppEntry[] = [
  app("chrome", "Google Chrome", "C:Program FilesGoogleChromechrome.exe"),
  app("chrome-dup", "Chrome", "C:Program FilesGoogleChromechrome.exe"),
  app("code", "Visual Studio Code", "C:Program FilesMicrosoft VS CodeCode.exe"),
  app("wechat", "微信", "C:Program FilesTencentWeChatWeChat.exe"),
  app("music", "网易云音乐", "C:Program FilesNetEaseCloudMusic.exe"),
  app("word", "Microsoft Word", "C:Program FilesMicrosoft OfficeWINWORD.EXE"),
];

describe("normalizeQuery", () => {
  it("折叠空白并保留中文", () => {
    expect(normalizeQuery("  WeChat  电脑  ")).toBe("wechat 电脑");
  });
});

describe("searchApps", () => {
  it("精确名称优先于前缀与子串", () => {
    const outcome = searchApps(apps, "Chrome");
    expect(outcome.hits[0]?.app.id).toBe("chrome-dup");
    expect(outcome.hits[0]?.kind).toBe("exact");
  });

  it("支持前缀、子串与词首匹配", () => {
    expect(matchApplication(apps[0]!, "goo")?.kind).toBe("prefix");
    expect(matchApplication(apps[0]!, "chrome")?.kind).not.toBeNull();
    expect(matchApplication(apps[2]!, "studio")?.kind).toBe("word");
  });

  it("错漏字符按子序列匹配", () => {
    const hit = matchApplication(apps[0]!, "chrme");
    expect(hit?.kind).toBe("fuzzy");
    expect(hit?.score).toBeGreaterThan(0);
  });

  it("中文名与拼音首字母命中同一应用", () => {
    expect(matchApplication(apps[3]!, "微信")?.kind).toContain("exact");
    expect(matchApplication(apps[3]!, "wx")?.kind).toBe("pinyin");
    expect(matchApplication(apps[4]!, "wyyy")?.kind).toBe("pinyin");
  });

  it("同一启动目标只返回一次，保留更优名称", () => {
    const outcome = searchApps(apps, "chrome");
    const ids = outcome.hits.map((hit) => hit.app.id);
    expect(ids).toEqual(["chrome-dup"]);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("无匹配返回空列表且不产生旧结果", () => {
    expect(searchApps(apps, "zzzz-not-exist").hits).toHaveLength(0);
  });

  it("超过查询预算时截断并标记", () => {
    let clock = 0;
    const manyApps = Array.from({ length: 40 }, (_, index) =>
      app(`chrome-${index}`, `Chrome ${index}`, `C:\\Apps\\chrome-${index}.exe`),
    );
    const outcome = searchApps(manyApps, "c", {
      budgetMs: 1,
      now: () => {
        clock += 1;
        return clock;
      },
    });
    expect(outcome.truncated).toBe(true);
  });

  it("取消后不再继续匹配", () => {
    const outcome = searchApps(apps, "c", { isAborted: () => true });
    expect(outcome.hits).toHaveLength(0);
    expect(outcome.truncated).toBe(true);
  });

  it("请求 ID 原样带回", () => {
    expect(searchApps(apps, "code", { requestId: 42 }).requestId).toBe(42);
  });
});
