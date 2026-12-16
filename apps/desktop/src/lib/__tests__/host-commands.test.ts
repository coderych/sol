// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { matchCommands, validateCommandMatches, HOST_COMMAND_IDS } from "@sol/core";
import { translate } from "../../composables/use-i18n.js";
import { hostCommandDescriptors } from "../host-commands.js";

afterEach(() => vi.unstubAllGlobals());

it.each([
  { query: "代理配置", id: "proxy" },
  { query: "背景", id: "background" },
  { query: "颜色", id: "colors" },
  { query: "daili", id: "proxy" },
  { query: "proxy", id: "proxy" },
  { query: "壁纸", id: "background" },
])("Windows 系统设置支持中文、英文和拼音：$query", ({ query, id }) => {
  vi.stubGlobal("navigator", { userAgent: "Windows NT 10.0" });
  const commands = hostCommandDescriptors(translate);
  const matches = matchCommands(commands, query, null);
  expect(matches[0]?.command.id).toBe(`sol:system:${id}`);
  expect(HOST_COMMAND_IDS).toContain(matches[0]!.command.id);
});

it("系统设置按平台与语言显示对应命令", () => {
  expect(
    hostCommandDescriptors(
      (key, params) => translate(key, params, "en-US"),
      "en-US",
      "windows",
    ).find((command) => command.id === "sol:system:proxy")?.name,
  ).toBe("Proxy");
  expect(
    hostCommandDescriptors(translate, "zh-CN", "windows").find(
      (command) => command.id === "sol:system:proxy",
    )?.name,
  ).toBe("代理");

  const macos = hostCommandDescriptors(translate, "zh-CN", "macos");
  expect(macos.some((command) => command.id === "sol:system:display")).toBe(true);
  expect(macos.find((command) => command.id === "sol:system:update")?.name).toBe("软件更新");
  expect(macos.some((command) => command.id === "sol:system:taskbar")).toBe(false);

  const linux = hostCommandDescriptors(translate, "zh-CN", "linux");
  expect(linux.some((command) => command.id === "sol:system:network")).toBe(true);
  expect(linux.some((command) => command.id === "sol:system:taskbar")).toBe(false);

  expect(
    hostCommandDescriptors(translate, "zh-CN", "unknown").some((command) =>
      command.id.startsWith("sol:system:"),
    ),
  ).toBe(false);
});

it("文件操作统一名称并移除重复的打开所在文件夹", () => {
  const commands = hostCommandDescriptors(translate);
  expect(validateCommandMatches(commands).ok).toBe(true);
  expect(commands.find((command) => command.id === "sol:open-directory")?.name).toBe("打开文件夹");
  expect(commands.some((command) => command.id === "sol:open-parent")).toBe(false);
});

it("内容操作按 matches 声明匹配，命令名称不触发操作", () => {
  const commands = hostCommandDescriptors(translate);
  expect(matchCommands(commands, "打开文件", null).map((hit) => hit.command.id)).not.toContain(
    "sol:open-file",
  );
  expect(matchCommands(commands, "打开链接", null).map((hit) => hit.command.id)).not.toContain(
    "sol:open-url",
  );
  expect(
    matchCommands(commands, "https://example.com", null).map((hit) => hit.command.id),
  ).toContain("sol:open-url");
});

it("普通命令的名称、关键词和拼音通过 matches 保留搜索评分", () => {
  const commands = hostCommandDescriptors(translate);
  for (const command of commands) expect(command).not.toHaveProperty("keywords");
  const settings = commands.find((command) => command.id === "sol:settings")!;
  expect(matchCommands([settings], settings.name, null)[0]?.score).toBe(1000);
  expect(matchCommands([settings], "settings", null)[0]).toMatchObject({
    score: 880,
    highlight: { field: "keyword", text: "settings", kind: "exact" },
  });
  expect(matchCommands([settings], "set", null)[0]?.score).toBe(852);
  expect(matchCommands([settings], "sz", null)[0]?.score).toBe(830);
});
