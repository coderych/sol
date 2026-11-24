import { describe, expect, it } from "vite-plus/test";
import fixtures from "../../../../../tests/fixtures/settings.json";
import hostCommands from "../../../../../tests/fixtures/host-commands.json";
import { HOST_COMMAND_IDS } from "../../contracts";
import { DEFAULT_SETTINGS, isValidHotkey, normalizeSettings, validateSettings } from "../index";

describe("validateSettings", () => {
  it("市场来源允许 16 项，超过上限时整次保存失败", () => {
    const sources = Array.from({ length: 16 }, (_, index) => ({
      id: `source-${index}`,
      name: `来源 ${index}`,
      kind: "index" as const,
      url: `https://example.com/${index}/index.json`,
      enabled: true,
    }));
    expect(validateSettings({ ...DEFAULT_SETTINGS, pluginSources: sources }).ok).toBe(true);
    const invalid = validateSettings({
      ...DEFAULT_SETTINGS,
      pluginSources: [
        ...sources,
        { ...sources[0]!, id: "extra", url: "https://example.com/extra" },
      ],
    });
    expect(invalid.ok).toBe(false);
    expect(invalid.issues.map((issue) => issue.field)).toContain("pluginSources");
  });

  it("Git 市场源按 URL、分支与路径组合判重", () => {
    const source = {
      name: "仓库",
      kind: "git" as const,
      url: "https://example.com/repo.git",
      reference: "main",
      enabled: true,
    };
    const value = {
      ...DEFAULT_SETTINGS,
      pluginSources: [
        { ...source, id: "a", path: "plugins/a" },
        { ...source, id: "b", path: "plugins/b" },
      ],
    };
    expect(validateSettings(value).ok).toBe(true);
    const duplicate = validateSettings({
      ...value,
      pluginSources: [
        { ...source, id: "a", path: "plugins/a" },
        { ...source, id: "b", path: "plugins/a" },
      ],
    });
    expect(duplicate.ok).toBe(false);
    expect(duplicate.issues.map((issue) => issue.field)).toContain("pluginSources");
  });

  it("Git 路径必须位于仓库内且只用于 Git 来源", () => {
    for (const path of ["../escape", "/absolute", "a\\b", "a//b", "./a", "a/../b"]) {
      const result = validateSettings({
        ...DEFAULT_SETTINGS,
        pluginSources: [
          {
            id: "a",
            name: "仓库",
            kind: "git",
            url: "https://example.com/repo.git",
            path,
            enabled: true,
          },
        ],
      });
      expect(result.ok, path).toBe(false);
    }
    const wrongKind = validateSettings({
      ...DEFAULT_SETTINGS,
      pluginSources: [
        {
          id: "a",
          name: "索引",
          kind: "index",
          url: "https://example.com/index.json",
          path: "plugins/a",
          enabled: true,
        },
      ],
    });
    expect(wrongKind.ok).toBe(false);
  });

  it("官方源哨兵地址受支持且播种默认关闭", () => {
    expect(DEFAULT_SETTINGS.officialMarketSeeded).toBe(false);
    const result = validateSettings({
      ...DEFAULT_SETTINGS,
      pluginSources: [
        {
          id: "sol-official-market",
          name: "官方插件",
          kind: "directory",
          url: "sol://official-market",
          enabled: true,
        },
      ],
    });
    expect(result.ok).toBe(true);
    const other = validateSettings({
      ...DEFAULT_SETTINGS,
      pluginSources: [
        {
          id: "other",
          name: "其他",
          kind: "directory",
          url: "sol://other",
          enabled: true,
        },
      ],
    });
    expect(other.ok).toBe(false);
  });

  it("宿主命令标识与原生共用夹具一致", () => {
    expect(HOST_COMMAND_IDS).toEqual(hostCommands);
    const value = {
      ...DEFAULT_SETTINGS,
      quickActions: [
        {
          id: "unknown",
          accelerator: "Ctrl+Alt+9",
          kind: "command",
          commandId: "plugin:unknown",
          enabled: false,
        },
      ],
    };
    expect(validateSettings(value).ok).toBe(false);
  });
  for (const fixture of fixtures) {
    it(`共享契约：${fixture.name}`, () => {
      const normalized = normalizeSettings(fixture.input);
      expect(normalized.value).toMatchObject(fixture.expected);
      expect(normalized.issues.map((issue) => issue.field).sort()).toEqual(
        [...fixture.issues].sort(),
      );
    });
  }
  it("默认值采用当前偏好并预置打开设置快捷动作", () => {
    expect(DEFAULT_SETTINGS).toMatchObject({
      hotkey: "Shift+Space",
      displayMode: "aggregate",
      autostart: true,
      showHotkeyHint: false,
      clearSearchIdle: "3m",
      returnToSearch: "3m",
      fileSearchDirectories: [],
      quickActions: [
        {
          id: "open-settings",
          accelerator: "Ctrl+Shift+S",
          kind: "settings",
          commandId: null,
          query: null,
          target: null,
          title: null,
          enabled: true,
        },
      ],
    });
    expect(validateSettings(DEFAULT_SETTINGS).ok).toBe(true);
  });

  it("忽略已移除的原生窗口效果配置", () => {
    const result = validateSettings({ ...DEFAULT_SETTINGS, nativeEffect: "acrylic" });
    expect(result.ok).toBe(true);
    expect(result.value).not.toHaveProperty("nativeEffect");
  });

  it("忽略旧配置中的结果字号且不再保存该字段", () => {
    const result = validateSettings({ ...DEFAULT_SETTINGS, fontSize: 40 });
    expect(result.ok).toBe(true);
    expect(result.value).not.toHaveProperty("fontSize");
  });

  it("默认对象通过校验", () => {
    const result = validateSettings(DEFAULT_SETTINGS);
    expect(result.ok).toBe(true);
    expect(result.issues).toHaveLength(0);
  });

  it("非法字段能被定位", () => {
    const result = validateSettings({
      ...DEFAULT_SETTINGS,
      blurPolicy: "sometimes",
      blurDelayMs: 5,
    });
    expect(result.ok).toBe(false);
    const fields = result.issues.map((issue) => issue.field);
    expect(fields).toContain("blurPolicy");
    expect(fields).toContain("blurDelayMs");
  });

  it("拒绝缺少修饰键的快捷键", () => {
    const result = validateSettings({ ...DEFAULT_SETTINGS, hotkey: "Space" });
    expect(result.ok).toBe(false);
    expect(result.issues.some((issue) => issue.field === "hotkey")).toBe(true);
  });

  it("忽略额外字段而不污染结果", () => {
    const result = validateSettings({ ...DEFAULT_SETTINGS, unexpected: true });
    expect(result.ok).toBe(true);
    expect("unexpected" in result.value).toBe(false);
  });

  it("文件加载时非法字段回退默认值并保留问题", () => {
    const normalized = normalizeSettings({ ...DEFAULT_SETTINGS, theme: "neon" });
    expect(normalized.value.theme).toBe(DEFAULT_SETTINGS.theme);
    expect(normalized.issues[0]?.field).toBe("theme");
  });

  it("校验新的展示与日志字段", () => {
    const result = validateSettings({
      ...DEFAULT_SETTINGS,
      displayMode: "grid",
      logLevel: "trace",
    });
    const fields = result.issues.map((issue) => issue.field);
    expect(fields).toEqual(expect.arrayContaining(["displayMode", "logLevel"]));
  });

  it("拒绝超出上限或含非字符串的数据源", () => {
    const result = validateSettings({
      ...DEFAULT_SETTINGS,
      fileSearchDirectories: ["C:\\a", 3, ...Array.from({ length: 9 }, () => "C:\\b")],
    });
    expect(result.ok).toBe(false);
    expect(result.issues.some((issue) => issue.field === "fileSearchDirectories")).toBe(true);
  });

  it("快捷动作不可与主快捷键或彼此冲突", () => {
    const duplicateMain = validateSettings({
      ...DEFAULT_SETTINGS,
      quickActions: [
        {
          id: "a",
          accelerator: DEFAULT_SETTINGS.hotkey,
          kind: "show",
          commandId: null,
          query: null,
          enabled: true,
        },
      ],
    });
    expect(duplicateMain.ok).toBe(false);

    const duplicateActions = validateSettings({
      ...DEFAULT_SETTINGS,
      quickActions: [
        {
          id: "a",
          accelerator: "Ctrl+Alt+1",
          kind: "show",
          commandId: null,
          query: null,
          enabled: true,
        },
        {
          id: "b",
          accelerator: "Control+Alt+1",
          kind: "settings",
          commandId: null,
          query: null,
          enabled: true,
        },
      ],
    });
    expect(duplicateActions.ok).toBe(false);
  });

  it("快捷动作可绑定应用、文件、目录和命令目标", () => {
    const base = {
      id: "a",
      accelerator: "Ctrl+Alt+1",
      commandId: null,
      query: null,
      title: "Target",
      enabled: true,
    } as const;
    for (const [kind, target] of [
      ["app", "app-id"],
      ["file", "C:\\Docs\\a.pdf"],
      ["directory", "C:\\Docs"],
    ] as const) {
      const result = validateSettings({
        ...DEFAULT_SETTINGS,
        quickActions: [{ ...base, kind, target }],
      });
      expect(result.ok).toBe(true);
    }
    const missing = validateSettings({
      ...DEFAULT_SETTINGS,
      quickActions: [{ ...base, kind: "app", target: null }],
    });
    expect(missing.ok).toBe(false);
    expect(missing.issues.some((issue) => issue.field.endsWith(".target"))).toBe(true);
  });

  it("禁用的快捷动作不参与冲突判断", () => {
    const result = validateSettings({
      ...DEFAULT_SETTINGS,
      quickActions: [
        {
          id: "a",
          accelerator: "Ctrl+Alt+1",
          kind: "show",
          commandId: null,
          query: null,
          enabled: false,
        },
        {
          id: "b",
          accelerator: "Ctrl+Alt+1",
          kind: "settings",
          commandId: null,
          query: null,
          enabled: true,
        },
      ],
    });
    expect(result.ok).toBe(true);
  });
});

describe("isValidHotkey", () => {
  it("接受常见组合", () => {
    expect(isValidHotkey("Alt+Space")).toBe(true);
    expect(isValidHotkey("Ctrl+Shift+F")).toBe(true);
  });

  it("拒绝裸按键与空值", () => {
    expect(isValidHotkey("F")).toBe(false);
    expect(isValidHotkey("")).toBe(false);
  });
});
