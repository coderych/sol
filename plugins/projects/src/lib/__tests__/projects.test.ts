import { describe, expect, it } from "vite-plus/test";
import {
  editorHelpText,
  fileUri,
  filterWorkspaces,
  groupWorkspaces,
  parseEditorHelp,
  readWorkspacePreferences,
  relativeTime,
  scopeLabel,
  shortPath,
  sourceLabel,
  stripWorkspaceTrigger,
} from "../projects.js";

const workspace = (
  source: "vscode" | "vscode-insiders" | "idea",
  name: string,
  path: string,
  openedAt?: number,
) => ({ source, sourceName: sourceLabel(source), name, path, openedAt });

const preferences = {
  showVscode: true,
  showIdea: true,
  maxItems: 10,
  openInNewWindow: true,
};

describe("readWorkspacePreferences", () => {
  it("默认在编辑器新窗口打开项目", () => {
    expect(readWorkspacePreferences({}).openInNewWindow).toBe(true);
    expect(readWorkspacePreferences({ openInNewWindow: true }).openInNewWindow).toBe(true);
  });

  it("显式关闭后改为复用编辑器窗口", () => {
    expect(readWorkspacePreferences({ openInNewWindow: false }).openInNewWindow).toBe(false);
  });

  it("非法值回退到默认设置", () => {
    const result = readWorkspacePreferences({
      showIdea: "no",
      maxItems: 9999,
      openInNewWindow: "false",
    });
    expect(result).toEqual({
      showVscode: true,
      showIdea: true,
      maxItems: 100,
      openInNewWindow: true,
    });
  });
});

describe("filterWorkspaces", () => {
  const items = [
    workspace("vscode", "sol", "C:\\Users\\me\\Workspace\\sol", 300),
    workspace("vscode-insiders", "insiders-demo", "C:\\Users\\me\\insiders", 250),
    workspace("idea", "backend", "C:\\Users\\me\\backend", 100),
  ];

  it("按来源开关过滤", () => {
    expect(
      filterWorkspaces(items, { ...preferences, showIdea: false }, "", "vscode").map(
        (item) => item.name,
      ),
    ).toEqual(["sol", "insiders-demo"]);
    expect(
      filterWorkspaces(items, { ...preferences, showVscode: false }, "", "idea").map(
        (item) => item.name,
      ),
    ).toEqual(["backend"]);
  });

  it("按页面范围与关键词过滤", () => {
    expect(filterWorkspaces(items, preferences, "", "vscode").map((item) => item.name)).toEqual([
      "sol",
      "insiders-demo",
    ]);
    expect(filterWorkspaces(items, preferences, "", "idea").map((item) => item.name)).toEqual([
      "backend",
    ]);
    expect(filterWorkspaces(items, preferences, "demo", "vscode").map((item) => item.name)).toEqual(
      ["insiders-demo"],
    );
    expect(filterWorkspaces(items, preferences, "WORKSPACE", "vscode")).toHaveLength(1);
  });

  it("限制返回条数", () => {
    expect(filterWorkspaces(items, { ...preferences, maxItems: 2 }, "", "vscode")).toHaveLength(2);
  });
});

describe("groupWorkspaces", () => {
  it("按来源分组并保持顺序", () => {
    const groups = groupWorkspaces([
      workspace("vscode", "a", "a"),
      workspace("idea", "b", "b"),
      workspace("vscode", "c", "c"),
    ]);
    expect(groups.map((group) => group.label)).toEqual(["VS Code", "IntelliJ IDEA"]);
    expect(groups[0]?.items.map((item) => item.name)).toEqual(["a", "c"]);
  });
});

describe("path and time", () => {
  it("中间省略长路径", () => {
    const path = "C:\\Users\\me\\Workspace\\very\\long\\folder\\project-name";
    expect(shortPath(path, 30)).toContain("project-name");
    expect(shortPath("C:\\a", 30)).toBe("C:\\a");
  });

  it("转换 file URI", () => {
    expect(fileUri("C:\\Users\\me\\Workspace\\sol")).toBe("file:///C:/Users/me/Workspace/sol");
    expect(fileUri("/Users/me/我的 项目")).toBe(
      "file:///Users/me/%E6%88%91%E7%9A%84%20%E9%A1%B9%E7%9B%AE",
    );
  });

  it("格式化相对时间", () => {
    const now = 10 * 24 * 60 * 60 * 1000;
    expect(relativeTime(now - 30_000, now)).toBe("刚刚");
    expect(relativeTime(now - 5 * 60_000, now)).toBe("5 分钟前");
    expect(relativeTime(now - 3 * 60 * 60_000, now)).toBe("3 小时前");
    expect(relativeTime(now - 2 * 24 * 60 * 60_000, now)).toBe("2 天前");
    expect(relativeTime(undefined, now)).toBe("");
  });
});

describe("query parsing", () => {
  it("去掉触发词", () => {
    expect(stripWorkspaceTrigger("vscode dashboard")).toBe("dashboard");
    expect(stripWorkspaceTrigger("vsc sol")).toBe("sol");
    expect(stripWorkspaceTrigger("idea backend")).toBe("backend");
    expect(stripWorkspaceTrigger("ij demo")).toBe("demo");
    expect(stripWorkspaceTrigger("intellij demo")).toBe("demo");
    expect(stripWorkspaceTrigger("vsc")).toBe("");
  });

  it("给出范围标题", () => {
    expect(scopeLabel("vscode")).toBe("VS Code");
    expect(scopeLabel("idea")).toBe("IntelliJ IDEA");
  });
});

describe("parseEditorHelp", () => {
  const details = {
    source: "vscode",
    editor: "VS Code",
    command: "code",
    reason: "editor-command-missing",
    title: "需要安装 VS Code 的命令行命令",
    hint: "没有找到可用的启动方式，请先安装 code 命令。",
    steps: ["确认已安装 VS Code", "勾选「添加到 PATH」", "完成后重启 Sol"],
    docsUrl: "https://code.visualstudio.com/docs/editor/command-line",
  };

  it("解析宿主的 EDITOR_NOT_FOUND 安装指引", () => {
    expect(parseEditorHelp({ code: "EDITOR_NOT_FOUND", details })).toEqual(details);
  });

  it("普通错误不会误判成「请安装命令」", () => {
    expect(parseEditorHelp(new Error("boom"))).toBeNull();
    expect(parseEditorHelp({ code: "TARGET_UNAVAILABLE", details })).toBeNull();
    expect(parseEditorHelp({ code: "EDITOR_NOT_FOUND" })).toBeNull();
    expect(parseEditorHelp(null)).toBeNull();
  });

  it("结构不完整或链接非法时拒绝渲染", () => {
    const parse = (patch: Record<string, unknown>) =>
      parseEditorHelp({ code: "EDITOR_NOT_FOUND", details: { ...details, ...patch } });
    expect(parse({ steps: [] })).toBeNull();
    expect(parse({ steps: ["ok", 1] })).toBeNull();
    expect(parse({ docsUrl: "javascript:alert(1)" })).toBeNull();
    expect(parse({ reason: "unknown" })).toBeNull();
    expect(parse({ source: "sublime" })).toBeNull();
    expect(parse({ command: "" })).toBeNull();
  });

  it("复制文本包含命令、编号步骤与官方文档", () => {
    const help = parseEditorHelp({ code: "EDITOR_NOT_FOUND", details });
    expect(help).not.toBeNull();
    if (!help) return;
    const text = editorHelpText(help);
    expect(text).toContain("需要安装 VS Code 的命令行命令");
    expect(text).toContain("1. 确认已安装 VS Code");
    expect(text).toContain("需要安装的命令：code");
    expect(text).toContain(details.docsUrl);
  });
});
