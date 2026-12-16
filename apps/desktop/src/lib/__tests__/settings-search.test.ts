import { afterEach, describe, expect, it } from "vite-plus/test";
import { setLanguage } from "../../composables/use-i18n.js";
import { matchesGeneralGroup, matchesSettingsSection } from "../settings-search.js";

afterEach(() => setLanguage("zh-CN"));

describe("settings search", () => {
  it("按设置名称命中分类并只展示相关分组", () => {
    expect(matchesSettingsSection("general", "主题")).toBe(true);
    expect(matchesGeneralGroup("appearance", "主题")).toBe(true);
    expect(matchesGeneralGroup("behavior", "主题")).toBe(false);
    expect(matchesSettingsSection("shortcuts", "主题")).toBe(false);
  });

  it("匹配说明、选项、快捷键和关于页内容", () => {
    expect(matchesGeneralGroup("behavior", "开机")).toBe(true);
    expect(matchesGeneralGroup("search", "空格")).toBe(true);
    expect(matchesGeneralGroup("window", "主屏幕")).toBe(true);
    expect(matchesGeneralGroup("index", "重建索引")).toBe(true);
    expect(matchesSettingsSection("shortcuts", "组合键")).toBe(true);
    expect(matchesSettingsSection("schedules", "运行记录")).toBe(true);
    expect(matchesSettingsSection("about", "日志")).toBe(true);
    expect(matchesGeneralGroup("reset", "恢复常规")).toBe(true);
  });

  it("空白查询恢复所有分类和分组，分类名显示整类设置", () => {
    for (const section of ["general", "shortcuts", "schedules", "about"] as const) {
      expect(matchesSettingsSection(section, "  ")).toBe(true);
    }
    expect(matchesGeneralGroup("window", "常规")).toBe(true);
    expect(matchesGeneralGroup("appearance", "")).toBe(true);
  });

  it("未命中的查询不显示设置", () => {
    for (const section of ["general", "shortcuts", "schedules", "about"] as const) {
      expect(matchesSettingsSection(section, "不存在的设置xyz")).toBe(false);
    }
  });

  it("切换语言后使用当前译文，忽略大小写和首尾空白", () => {
    setLanguage("en-US");
    expect(matchesSettingsSection("general", "  THEME  ")).toBe(true);
    expect(matchesGeneralGroup("appearance", "  THEME  ")).toBe(true);
    expect(matchesGeneralGroup("search", "Space")).toBe(true);
    expect(matchesGeneralGroup("window", "primary monitor")).toBe(true);
    expect(matchesSettingsSection("about", "EXPORT LOGS")).toBe(true);
    expect(matchesSettingsSection("schedules", "NEXT RUN")).toBe(true);
    expect(matchesSettingsSection("general", "主题")).toBe(false);
  });
});
