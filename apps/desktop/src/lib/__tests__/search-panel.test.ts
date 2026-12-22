// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import { DEFAULT_SETTINGS, type ClipboardSnapshot } from "@sol/core";
import SearchPanel from "../../components/SearchPanel.vue";
import { setLanguage } from "../../composables/use-i18n.js";

const mocks = vi.hoisted(() => ({
  launch: vi.fn(),
  clipboardRead: vi.fn(),
  clipboardLatest: vi.fn().mockResolvedValue({ baseline: true }),
  search: vi.fn(),
  list: vi.fn(),
  candidates: vi.fn(),
  appRows: [] as any[],
  fileRows: [] as any[],
  pluginRows: [] as any[],
  appRevision: -1,
  fileRevision: -1,
  files: vi.fn(),
  pins: [] as any[],
  pinSet: vi.fn(),
  listeners: new Map<string, (payload: unknown) => void>(),
  settings: null as any,
  usageRecords: [] as unknown[],
  hide: vi.fn(),
  escape: vi.fn(),
  removeUsage: vi.fn(),
  notify: vi.fn().mockResolvedValue(undefined),
  geometry: vi.fn().mockResolvedValue(420),
  command: vi.fn().mockResolvedValue(undefined),
  runPlugin: vi.fn(),
  searchSuggestions: vi.fn(),
  selectSuggestion: vi.fn(),
}));

vi.mock("@sol/core", async (importOriginal) => {
  const original = await importOriginal<typeof import("@sol/core")>();
  return {
    ...original,
    searchColumnar: mocks.search.mockImplementation(original.searchColumnar),
  };
});
vi.mock("@/composables/use-settings", async () => {
  const { ref } = await import("vue");
  const snapshot = ref(null);
  mocks.settings = snapshot;
  return {
    useSettings: () => ({ snapshot, error: ref(null), ensureLoaded: async () => {} }),
  };
});
vi.mock("@/lib/host", () => ({
  asHostError: (cause: unknown) => ({ code: "unknown", message: String(cause) }),
  listenHost: async (event: string, handler: (payload: unknown) => void) => {
    mocks.listeners.set(event, (payload: any) => {
      if (event === "apps:indexed" && payload.revision >= mocks.appRevision) {
        mocks.appRows = payload.apps;
        mocks.appRevision = payload.revision;
      }
      handler(payload);
    });
    return () => mocks.listeners.delete(event);
  },
  host: {
    pluginsCommands: async () => mocks.pluginRows,
    searchCandidates: mocks.candidates,
    appsList: async () => {
      const snapshot = await mocks.list();
      if (snapshot.revision >= mocks.appRevision) {
        mocks.appRows = snapshot.apps;
        mocks.appRevision = snapshot.revision;
      }
      return { ...snapshot, apps: [] };
    },
    appsRescan: () => mocks.list(),
    clipboardLatest: mocks.clipboardLatest,
    clipboardRead: mocks.clipboardRead,
    revokePathToken: async () => {},
    releaseCachedAsset: async () => {},
    usageList: async () => mocks.usageRecords,
    pinnedList: async () => mocks.pins,
    pinnedSet: mocks.pinSet,
    usageRemove: mocks.removeUsage,
    notifyError: mocks.notify,
    filesState: async () => {
      const snapshot = await mocks.files();
      if (snapshot.revision >= mocks.fileRevision) {
        mocks.fileRows = snapshot.files;
        mocks.fileRevision = snapshot.revision;
      }
      return { ...snapshot, files: [] };
    },
    filesRescan: mocks.files,
    commandsRun: mocks.command,
    pluginsRun: mocks.runPlugin,
    searchPluginSuggestions: mocks.searchSuggestions,
    selectPluginSuggestion: mocks.selectSuggestion,
    windowSetSize: async () => {},
    windowSearchGeometry: mocks.geometry,
    appsLaunch: mocks.launch,
    windowHide: mocks.hide,
    windowEscape: mocks.escape,
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("@/components/EntityIcon.vue", () => ({
  default: {
    props: ["appId", "commandId", "src"],
    template: '<i :data-app-id="appId" :data-command-id="commandId" :data-src="src" />',
  },
}));
vi.mock("@sol/ui", () => ({
  ActionBar: {
    template:
      '<footer data-slot="action-bar"><slot name="left" /><slot name="right" /><slot /></footer>',
  },
  Kbd: {
    props: ["size"],
    template: '<kbd data-slot="kbd"><slot /></kbd>',
  },
  ScrollArea: {
    props: { vertical: { type: Boolean, default: true } },
    template:
      '<div data-test-scroll-area :data-vertical="String(vertical)"><div data-reka-scroll-area-viewport><div><slot /></div></div></div>',
  },
}));

function setPinnedFixture(_key: string, json: string): void {
  mocks.pins = JSON.parse(json).map((result: any) => ({
    key: result.id,
    kind: result.kind,
    title: result.title,
    target: result.target,
    args: "",
  }));
}

let app: App;
let root: HTMLDivElement;
async function input(value: string, settle = true): Promise<void> {
  const element = root.querySelector("input")!;
  element.value = value;
  element.dispatchEvent(new Event("input", { bubbles: true }));
  await nextTick();
  await vi.advanceTimersByTimeAsync(settle ? 150 : 0);
}
const results = () => root.querySelector<HTMLElement>("#sol-search-results");
const firstRow = () => root.querySelector<HTMLElement>('[role="option"]');

it("disabled pinned plugin commands collapse the panel and restore with their stable ID", async () => {
  app.unmount();
  const id = "com.example.tools:search:a";
  mocks.pluginRows = [{ id, pluginId: "com.example.tools", name: "A 搜索" }];
  mocks.pins = [{ key: `command:${id}`, kind: "command", title: "A 搜索", target: id, args: "" }];
  mocks.settings.value.value = { ...DEFAULT_SETTINGS, displayMode: "aggregate", showRecent: false };
  app = createApp(SearchPanel, { active: true });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(150);
  expect(firstRow()?.textContent).toContain("A 搜索");
  mocks.settings.value.value.commandPreferences = { [id]: { enabled: false } };
  await vi.advanceTimersByTimeAsync(150);
  expect(results()).toBeNull();
  expect(mocks.pins).toHaveLength(1);
  mocks.settings.value.value.commandPreferences = { [id]: { enabled: true } };
  await vi.advanceTimersByTimeAsync(150);
  expect(firstRow()?.textContent).toContain("A 搜索");
  mocks.pluginRows = [];
  mocks.listeners.get("plugins:changed")!({});
  await vi.advanceTimersByTimeAsync(150);
  expect(results()).toBeNull();
});
const callsFor = (needle: string) =>
  mocks.search.mock.calls.filter(
    (call) => (call[0] as { query?: string } | undefined)?.query === needle,
  );

it("collapses the result area when aggregate mode has no recent or pinned items", async () => {
  app.unmount();
  mocks.settings.value.value = { ...DEFAULT_SETTINGS, displayMode: "aggregate", showRecent: true };
  app = createApp(SearchPanel, { active: true });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(150);
  expect(results()).toBeNull();

  mocks.usageRecords = [
    {
      key: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    },
  ];
  mocks.listeners.get("window:shown")!(undefined);
  await vi.advanceTimersByTimeAsync(150);
  expect(results()).not.toBeNull();
  expect(firstRow()?.title).toContain("Chrome.exe");
});

it("uses the current work area budget without a minimum height and ignores late geometry", async () => {
  app.unmount();
  mocks.settings.value.value.displayMode = "aggregate";
  app = createApp(SearchPanel, { active: true });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(0);
  await input("chrome");
  let old!: (height: number) => void;
  mocks.geometry.mockImplementationOnce(
    () =>
      new Promise<number>((resolve) => {
        old = resolve;
      }),
  );
  mocks.listeners.get("window:geometry-changed")!({});
  mocks.geometry.mockResolvedValueOnce(0);
  mocks.listeners.get("window:geometry-changed")!({});
  await vi.advanceTimersByTimeAsync(0);
  expect(results()?.style.height).toBe("0px");
  old(420);
  await vi.advanceTimersByTimeAsync(0);
  expect(results()?.style.height).toBe("0px");
  mocks.geometry.mockResolvedValueOnce(83);
  mocks.listeners.get("window:geometry-changed")!({});
  await vi.advanceTimersByTimeAsync(0);
  expect(results()?.style.height).toBe("83px");
});

it("only exposes the results scrollbar when measured content exceeds the work area budget", async () => {
  app.unmount();
  mocks.settings.value.value = { ...DEFAULT_SETTINGS, displayMode: "list", showRecent: true };
  mocks.geometry.mockResolvedValue(120);
  app = createApp(SearchPanel, { active: true });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(0);
  await input("chrome");
  const scrollArea = () => root.querySelector<HTMLElement>("[data-test-scroll-area]");
  expect(results()?.className).not.toContain("transition-[height]");
  expect(scrollArea()?.dataset.vertical).toBe("false");

  const content = root.querySelector<HTMLElement>("[data-reka-scroll-area-viewport] > div")!;
  vi.spyOn(content, "getBoundingClientRect").mockReturnValue({
    height: 400,
    width: 720,
    x: 0,
    y: 0,
    top: 0,
    left: 0,
    right: 720,
    bottom: 400,
    toJSON: () => ({}),
  } as DOMRect);
  await input("calc");
  await nextTick();
  expect(results()?.style.height).toBe("120px");
  expect(scrollArea()?.dataset.vertical).toBe("true");
});

function indexSnapshot(names: string[], revision: number) {
  return {
    count: names.length,
    apps: names.map((name) => ({
      id: name,
      name,
      target: `${name}.exe`,
      args: "",
      workingDir: null,
      iconTarget: null,
      source: "start-menu",
    })),
    revision,
    scannedAt: revision,
    indexing: false,
    error: null,
  };
}

beforeEach(async () => {
  vi.useFakeTimers();
  mocks.clipboardLatest.mockResolvedValue({ baseline: true });
  mocks.search.mockClear();
  mocks.appRevision = -1;
  mocks.fileRevision = -1;
  mocks.appRows = [];
  mocks.fileRows = [];
  mocks.pluginRows = [];
  mocks.candidates
    .mockReset()
    .mockImplementation(async () => ({ apps: mocks.appRows, files: mocks.fileRows }));
  mocks.launch.mockClear();
  mocks.hide.mockClear();
  mocks.escape.mockClear();
  mocks.notify.mockClear();
  mocks.command.mockReset().mockResolvedValue(undefined);
  mocks.runPlugin.mockReset().mockResolvedValue({ type: "script", afterSuccess: "hide" });
  mocks.searchSuggestions.mockReset().mockResolvedValue([]);
  mocks.selectSuggestion.mockReset().mockResolvedValue(true);
  mocks.geometry.mockReset().mockResolvedValue(420);
  mocks.pins = [];
  mocks.pinSet.mockReset().mockImplementation(async (entry: any, pinned: boolean) => {
    mocks.pins = pinned
      ? [...mocks.pins, entry]
      : mocks.pins.filter((pin) => pin.key !== entry.key);
    return mocks.pins;
  });
  mocks.removeUsage.mockReset();
  mocks.removeUsage.mockImplementation(async (key: string) => {
    mocks.usageRecords = mocks.usageRecords.filter((record: any) => record.key !== key);
  });
  mocks.listeners.clear();
  mocks.settings.value = {
    value: { ...DEFAULT_SETTINGS, displayMode: "list" },
    revision: 1,
    diagnostics: [],
    hotkey: { accelerator: DEFAULT_SETTINGS.hotkey, registered: true, error: null },
  };
  mocks.usageRecords.length = 0;
  mocks.list.mockResolvedValue(indexSnapshot(["Chrome", "Calculator"], 1));
  mocks.files.mockReset().mockResolvedValue({
    files: [],
    roots: [],
    count: 0,
    revision: 0,
    indexing: false,
    scannedAt: 1,
    error: null,
    truncated: false,
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(SearchPanel, { active: false });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(0);
});
afterEach(() => {
  app.unmount();
  root.remove();
  localStorage.removeItem("sol.pinned-results");
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLanguage("zh-CN");
});

describe("搜索快照与输入", () => {
  it("语言切换重新计算当前查询的宿主指令名称", async () => {
    await input("https://example.com");
    const urlRow = () =>
      [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
        (row) => row.title === "sol:open-url",
      );
    expect(urlRow()?.textContent).toContain("打开链接");
    setLanguage("en-US");
    await vi.advanceTimersByTimeAsync(150);
    expect(urlRow()?.textContent).toContain("Open link");
    expect(root.querySelector("input")!.value).toBe("https://example.com");
    setLanguage("zh-CN");
    await vi.advanceTimersByTimeAsync(150);
    expect(urlRow()?.textContent).toContain("打开链接");
  });
  it("执行期间重复点击和 Enter 只启动一次，结束后可以再次执行", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    let finish!: () => void;
    mocks.launch.mockImplementationOnce(() => new Promise<void>((resolve) => (finish = resolve)));
    firstRow()!.click();
    firstRow()!.click();
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(mocks.launch).toHaveBeenCalledExactlyOnceWith("Chrome");
    finish();
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.launch).toHaveBeenCalledTimes(2);
  });
  it.each(["list", "aggregate"])("%s 模式空格打开选中结果并清空查询", async (displayMode) => {
    app.unmount();
    mocks.settings.value.value.displayMode = displayMode;
    mocks.settings.value.value.spaceToOpen = true;
    mocks.list.mockResolvedValue(indexSnapshot(["Chrome", "Chrome Canary"], 1));
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    expect(firstRow()?.textContent).toContain("Chrome");
    const field = root.querySelector("input")!;
    field.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: displayMode === "list" ? "ArrowDown" : "ArrowRight",
        bubbles: true,
      }),
    );
    await nextTick();
    expect(root.querySelector('[role="option"][aria-selected="true"]')?.textContent).toContain(
      "Chrome Canary",
    );
    const event = new KeyboardEvent("keydown", {
      key: " ",
      code: "Space",
      bubbles: true,
      cancelable: true,
    });
    field.dispatchEvent(event);
    await vi.advanceTimersByTimeAsync(0);
    expect(event.defaultPrevented).toBe(true);
    expect(mocks.launch).toHaveBeenCalledExactlyOnceWith("Chrome Canary");
    expect(field.value).toBe("");
    expect(mocks.hide).toHaveBeenCalledOnce();
  });

  it("空格打开开关立即生效，关闭时保留输入", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    const field = root.querySelector("input")!;
    const space = () =>
      new KeyboardEvent("keydown", { key: " ", code: "Space", bubbles: true, cancelable: true });
    const disabled = space();
    field.dispatchEvent(disabled);
    expect(disabled.defaultPrevented).toBe(false);
    expect(mocks.launch).not.toHaveBeenCalled();
    mocks.settings.value.value.spaceToOpen = true;
    await nextTick();
    field.dispatchEvent(space());
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.launch).toHaveBeenCalledExactlyOnceWith("Chrome");
  });

  it("执行宿主命令后按设置清空查询", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("https://example.com");
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (option) => option.title === "sol:open-url",
    )!;
    row.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledWith(
      "sol:open-url",
      "https://example.com",
      expect.any(String),
    );
    expect(root.querySelector("input")!.value).toBe("");
    expect(mocks.hide).toHaveBeenCalled();
  });

  it("关闭执行后清空时保留宿主命令查询", async () => {
    mocks.settings.value.value.clearQueryAfterLaunch = false;
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("https://example.com");
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (option) => option.title === "sol:open-url",
    )!;
    row.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledTimes(1);
    expect(root.querySelector("input")!.value).toBe("https://example.com");
  });

  it.each([
    { label: "script 成功", outcome: { type: "script", afterSuccess: "keep" } },
    { label: "ui 页面进入成功", outcome: { type: "ui", sessionId: "session-1" } },
  ])("插件 $label 后按设置清空查询", async ({ outcome }) => {
    mocks.runPlugin.mockResolvedValueOnce(outcome);
    mocks.pluginRows = [
      {
        id: "com.example.tools:run",
        pluginId: "com.example.tools",
        name: "运行脚本",
        type: "script",
        variantId: null,
      },
    ];
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("运行脚本");
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (option) => option.title === "com.example.tools:run",
    )!;
    expect(row).toBeDefined();
    row.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.runPlugin).toHaveBeenCalledExactlyOnceWith(
      "com.example.tools:run",
      "运行脚本",
      undefined,
    );
    expect(root.querySelector("input")!.value).toBe("");
  });

  it("返回启动器时立即恢复关键字结果而不是先显示最近使用", async () => {
    mocks.runPlugin.mockResolvedValueOnce({ type: "ui", sessionId: "session-1" });
    mocks.pluginRows = [
      {
        id: "com.example.tools:run-a",
        pluginId: "com.example.tools",
        name: "运行脚本 A",
        type: "script",
        variantId: null,
      },
      {
        id: "com.example.tools:run-b",
        pluginId: "com.example.tools",
        name: "运行脚本 B",
        type: "script",
        variantId: null,
      },
    ];
    mocks.usageRecords = [
      {
        key: "app:chrome.exe\u0000",
        kind: "app",
        title: "Chrome",
        target: "Chrome.exe",
        useCount: 1,
        lastUsedAt: 1,
      },
    ];
    mocks.settings.value.value.displayMode = "aggregate";
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("运行脚本");
    const selected = () => root.querySelector<HTMLElement>('[role="option"][aria-selected="true"]');
    const field = root.querySelector("input")!;
    for (
      let step = 0;
      step < 20 && !selected()?.title.includes("com.example.tools:run-b");
      step += 1
    ) {
      field.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
      await nextTick();
    }
    expect(selected()?.title).toContain("com.example.tools:run-b");
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()?.title).toContain("Chrome.exe");

    mocks.listeners.get("quick:search")!("运行脚本");
    await nextTick();
    expect(root.querySelector("input")!.value).toBe("运行脚本");
    expect(firstRow()?.title).toContain("com.example.tools:run-a");
    expect(selected()?.title).toContain("com.example.tools:run-b");

    await vi.advanceTimersByTimeAsync(150);
    expect(selected()?.title).toContain("com.example.tools:run-b");
  });

  it("返回启动器后保持第 22 项激活位置，不被后台刷新移到第 21 项", async () => {
    mocks.runPlugin.mockResolvedValueOnce({ type: "ui", sessionId: "session-1" });
    mocks.settings.value.value.maxResults = 50;
    mocks.pluginRows = [
      ...Array.from({ length: 21 }, (_, index) => ({
        id: `com.example.tools:run-${index}`,
        pluginId: "com.example.tools",
        name: `历史运行 ${String(index + 1).padStart(2, "0")}`,
        type: "ui",
        variantId: null,
      })),
      {
        id: "com.example.suggest:provide",
        pluginId: "com.example.suggest",
        name: "建议提供者",
        type: "ui",
        suggest: true,
        variantId: null,
      },
    ];
    mocks.searchSuggestions.mockImplementation(async (commandId: string) =>
      commandId === "com.example.suggest:provide"
        ? [{ id: "one", title: "动态历史建议", subtitle: "实时返回" }]
        : [],
    );
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("历史");
    for (let attempt = 0; attempt < 5; attempt += 1) {
      await vi.advanceTimersByTimeAsync(50);
      await nextTick();
    }
    for (let flush = 0; flush < 5; flush += 1) await Promise.resolve();
    await nextTick();
    const selected = () => root.querySelector<HTMLElement>('[role="option"][aria-selected="true"]');
    expect(mocks.searchSuggestions).toHaveBeenCalledWith("com.example.suggest:provide", "历史");
    expect(root.querySelectorAll('[role="option"]')).toHaveLength(22);
    expect(selected()?.textContent).toContain("历史运行 01");
    const field = root.querySelector("input")!;
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
    await nextTick();
    expect(selected()?.textContent).toContain("动态历史建议");

    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await vi.advanceTimersByTimeAsync(0);
    mocks.listeners.get("window:shown")!(undefined);
    mocks.listeners.get("quick:search")!("历史");
    await nextTick();
    expect(selected()?.textContent).toContain("动态历史建议");

    await vi.advanceTimersByTimeAsync(500);
    expect(root.querySelectorAll('[role="option"]')).toHaveLength(22);
    expect(selected()?.textContent).toContain("动态历史建议");
  });

  it("插件执行失败保留查询并反馈原因", async () => {
    mocks.runPlugin.mockRejectedValueOnce(new Error("plugin failed"));
    mocks.pluginRows = [
      {
        id: "com.example.tools:run",
        pluginId: "com.example.tools",
        name: "运行脚本",
        type: "script",
        variantId: null,
      },
    ];
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("运行脚本");
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (option) => option.title === "com.example.tools:run",
    )!;
    row.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(root.querySelector("input")!.value).toBe("运行脚本");
    expect(mocks.hide).not.toHaveBeenCalled();
  });

  it("空格打开不影响其他输入框、按钮和 IME 选字", async () => {
    app.unmount();
    mocks.settings.value.value.spaceToOpen = true;
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    const otherInput = document.createElement("input");
    root.append(otherInput);
    for (const target of [otherInput, root.querySelector("button")!]) {
      const event = new KeyboardEvent("keydown", {
        key: " ",
        code: "Space",
        bubbles: true,
        cancelable: true,
      });
      target.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
    }
    root
      .querySelector("input")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: " ", code: "Space", isComposing: true, bubbles: true }),
      );
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it.each([
    { paths: ["C:/tests/README"], kinds: ["file"], id: "sol:open-file" },
    { paths: ["C:/tests/folder.with.dot"], kinds: ["folder"], id: "sol:open-directory" },
    {
      paths: ["C:/tests/README", "C:/tests/folder.with.dot"],
      kinds: ["file", "folder"],
      id: "sol:copy-path",
    },
  ])("文件操作 $id 传递整组路径句柄，不依赖查询文本", async ({ paths, kinds, id }) => {
    app.unmount();
    const tokens = paths.map((_, index) => `path-${index}`);
    mocks.clipboardRead.mockResolvedValue({
      revision: 201,
      text: null,
      html: null,
      files: paths,
      fileTokens: tokens,
      fileKinds: kinds,
      imagePath: null,
    });
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
    await vi.advanceTimersByTimeAsync(0);
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (row) => row.title === id,
    )!;
    expect(row).toBeDefined();
    row.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledWith(id, paths.join("\n"), expect.any(String), tokens);
    expect(mocks.hide).toHaveBeenCalled();
  });

  it("搜索系统设置后执行固定命令并隐藏窗口", async () => {
    app.unmount();
    vi.stubGlobal("navigator", { userAgent: "Windows NT 10.0" });
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("代理配置");
    expect(firstRow()?.title).toBe("sol:system:proxy");
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledWith("sol:system:proxy", undefined, "代理");
    expect(mocks.hide).toHaveBeenCalled();
  });

  it("已固定的系统设置使用当前名称，去掉历史标题前缀", async () => {
    app.unmount();
    vi.stubGlobal("navigator", { userAgent: "Windows NT 10.0" });
    mocks.settings.value.value.displayMode = "aggregate";
    mocks.pins = [
      {
        key: "command:sol:system:proxy",
        kind: "command",
        target: "sol:system:proxy",
        title: "系统设置：代理",
        args: "",
      },
    ];
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(150);
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find((row) =>
      row.title.includes("sol:system:proxy"),
    )!;
    expect(row.textContent).toContain("代理");
    expect(row.textContent).not.toContain("系统设置：");
  });

  it("已固定的插件指令使用插件图标和当前名称", async () => {
    app.unmount();
    const id = "com.example.search:google";
    mocks.pluginRows = [
      {
        id,
        pluginId: "com.example.search",
        name: "使用 Google 搜索",
        iconUrl: "/plugin-icons/google.svg",
      },
    ];
    mocks.settings.value.value = {
      ...DEFAULT_SETTINGS,
      displayMode: "aggregate",
      showRecent: false,
    };
    mocks.pins = [
      {
        key: `command:${id}`,
        kind: "command",
        target: id,
        title: "旧标题",
        args: "",
      },
    ];
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(150);
    const row = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find((option) =>
      option.title.includes(id),
    )!;
    expect(row.textContent).toContain("使用 Google 搜索");
    expect(row.textContent).not.toContain("旧标题");
    const icon = row.querySelector("i")!;
    expect(icon.getAttribute("data-command-id")).toBe(id);
    expect(icon.getAttribute("data-src")).toBe("/plugin-icons/google.svg");
  });

  it("迟到的数据库响应不能覆盖新查询，状态快照不携带全量索引", async () => {
    let resolveOld!: (value: unknown) => void;
    mocks.candidates.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveOld = resolve;
        }),
    );
    await input("chrome");
    await input("calculator", false);
    resolveOld({ apps: indexSnapshot(["Chrome"], 1).apps, files: [] });
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()).toBeNull();
    await vi.advanceTimersByTimeAsync(300);
    expect(firstRow()?.title).toBe("Calculator.exe");
    expect(callsFor("chrome")).toHaveLength(0);
    expect(mocks.candidates).toHaveBeenCalledWith("calculator", "calculator", expect.any(Array));
  });

  it("数据库查询失败保留宿主指令，下一次输入重试应用搜索", async () => {
    mocks.candidates.mockRejectedValueOnce(new Error("database unavailable"));
    await input("https://example.com");
    expect(firstRow()?.title).toBe("sol:open-url");
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("database unavailable"));
    await input("calculator");
    expect(firstRow()?.title).toBe("Calculator.exe");
  });
  it("Provider 保留查询原文的前后空白", async () => {
    const raw = "  https://example.com  ";
    await input(raw);
    expect(callsFor(raw)).toHaveLength(1);
    expect(firstRow()?.textContent).toContain("打开链接");
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledWith(
      "sol:open-url",
      "https://example.com",
      expect.any(String),
    );
  });
  it("固定项写入失败保留原状态，成功才出现在空查询聚合中", async () => {
    mocks.settings.value.value.displayMode = "aggregate";
    await input("chrome");
    const openPinMenu = async () => {
      firstRow()!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
      await nextTick();
      return [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((button) =>
        button.textContent?.includes("固定"),
      )!;
    };
    mocks.pinSet.mockRejectedValueOnce(new Error("pin write failed"));
    (await openPinMenu()).click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.pins).toHaveLength(0);
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("pin write failed"));
    (await openPinMenu()).click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.pins[0]).toMatchObject({
      key: "app:chrome.exe\u0000",
      target: "Chrome.exe",
      args: "",
    });
    await input("");
    expect(root.querySelector('section[aria-label="固定"]')).not.toBeNull();
    expect(localStorage.getItem("sol.pinned-results")).toBeNull();
  });
  it("文件状态迟到时不能覆盖新索引，查询从数据库取候选", async () => {
    let resolve!: (snapshot: unknown) => void;
    mocks.files.mockReturnValueOnce(
      new Promise((done) => {
        resolve = done;
      }),
    );
    mocks.listeners.get("files:indexed")!(undefined);
    mocks.files.mockResolvedValueOnce({
      files: [{ path: "C:/new.txt", name: "new.txt", parent: "C:/", isDirectory: false }],
      roots: ["C:/"],
      count: 1,
      revision: 3,
      indexing: false,
      error: null,
      scannedAt: 3,
      truncated: false,
    });
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    resolve({
      files: [],
      roots: [],
      count: 0,
      revision: 2,
      indexing: false,
      error: "old error",
      scannedAt: 2,
      truncated: false,
    });
    await vi.advanceTimersByTimeAsync(0);
    await input("new");
    expect(firstRow()?.title).toBe("C:/new.txt");
    expect(mocks.notify).not.toHaveBeenCalledWith(expect.stringContaining("old error"));
    mocks.settings.value.value.fileSearchEnabled = false;
    await nextTick();
    expect(firstRow()).toBeNull();
  });

  it("首次扫描或索引失败时仍可匹配宿主指令", async () => {
    mocks.files.mockResolvedValueOnce({
      files: [],
      roots: [],
      count: 0,
      revision: 1,
      indexing: true,
      error: null,
      scannedAt: null,
      truncated: false,
    });
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    await input("https://example.com");
    expect(firstRow()?.title).toBe("sol:open-url");
    expect(root.textContent).not.toContain("未找到匹配结果");
    mocks.files.mockRejectedValueOnce(new Error("file access failed"));
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.textContent).not.toContain("未找到匹配结果");
    expect(firstRow()?.title).toBe("sol:open-url");
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("file access failed"));
  });
  it("restores text and a backward selection when the window is shown again", async () => {
    await input("Chrome Canary");
    const field = root.querySelector("input")!;
    field.setSelectionRange(2, 8, "backward");
    field.dispatchEvent(new Event("select", { bubbles: true }));
    mocks.listeners.get("window:hidden")!(undefined);
    field.blur();
    mocks.listeners.get("window:shown")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(field.value).toBe("Chrome Canary");
    expect([field.selectionStart, field.selectionEnd, field.selectionDirection]).toEqual([
      2,
      8,
      "backward",
    ]);
  });

  it("keeps matching results visible while refreshing after the window is shown", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    expect(firstRow()?.title).toBe("Chrome.exe");
    mocks.listeners.get("window:hidden")!(undefined);
    mocks.listeners.get("window:shown")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.querySelector("input")!.value).toBe("chrome");
    expect(firstRow()?.title).toBe("Chrome.exe");
    await vi.advanceTimersByTimeAsync(300);
    expect(firstRow()?.title).toBe("Chrome.exe");
  });

  it.each([
    { displayMode: "aggregate", clearSearchIdle: "3m" },
    { displayMode: "aggregate", clearSearchIdle: "onShow" },
    { displayMode: "aggregate", clearSearchIdle: "immediate" },
  ])(
    "$displayMode / $clearSearchIdle: 重新打开空查询时保留最近使用节点和高度，响应后更新历史",
    async ({ displayMode, clearSearchIdle }) => {
      app.unmount();
      mocks.settings.value.value.displayMode = displayMode;
      mocks.settings.value.value.clearSearchIdle = clearSearchIdle;
      mocks.usageRecords = [
        {
          key: "app:chrome.exe\u0000",
          kind: "app",
          title: "Chrome",
          target: "Chrome.exe",
          useCount: 1,
          lastUsedAt: 1,
        },
      ];
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      const row = firstRow();
      const height = results()!.style.height;
      expect(row?.title).toContain("Chrome.exe");
      let resolve!: (value: unknown) => void;
      mocks.candidates.mockImplementationOnce(
        () =>
          new Promise((done) => {
            resolve = done;
          }),
      );
      mocks.usageRecords = [
        {
          key: "app:calculator.exe\u0000",
          kind: "app",
          title: "Calculator",
          target: "Calculator.exe",
          useCount: 1,
          lastUsedAt: 2,
        },
      ];
      mocks.listeners.get("window:hidden")!(undefined);
      mocks.listeners.get("window:shown")!(undefined);
      await vi.advanceTimersByTimeAsync(0);
      expect(firstRow()).toBe(row);
      expect(results()!.style.height).toBe(height);
      expect(root.textContent).not.toContain("暂无最近使用");
      resolve({ apps: mocks.appRows, files: mocks.fileRows });
      await vi.advanceTimersByTimeAsync(0);
      expect(firstRow()?.title).toContain("Calculator.exe");
    },
  );

  it("clears the query on show when configured", async () => {
    app.unmount();
    mocks.settings.value.value.clearSearchIdle = "onShow";
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    mocks.listeners.get("window:hidden")!(undefined);
    mocks.listeners.get("window:shown")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.querySelector("input")!.value).toBe("");
    expect(firstRow()?.title).not.toBe("Chrome.exe");
  });

  it("places the caret at the end for new programmatic input without a saved selection", async () => {
    mocks.listeners.get("quick:search")!("Chrome");
    await vi.advanceTimersByTimeAsync(0);
    const field = root.querySelector("input")!;
    expect([field.selectionStart, field.selectionEnd]).toEqual([6, 6]);
  });

  it("keeps system notifications out of the search panel", async () => {
    expect(mocks.listeners.has("plugin:toast")).toBe(false);
    expect(root.querySelector('[role="status"]')).toBeNull();
    expect(mocks.hide).not.toHaveBeenCalled();
  });
  it.each([
    {
      files: ["C:/tests/README"],
      fileKinds: ["file"],
      inputKinds: ["files"],
      facts: [{ kind: "file", name: "README" }],
    },
    {
      files: ["C:/tests/folder.with.dot"],
      fileKinds: ["folder"],
      inputKinds: ["files"],
      facts: [{ kind: "folder", name: "folder.with.dot" }],
    },
    {
      files: [],
      fileKinds: [],
      imagePath: "C:/tests/image.png",
      imageWidth: 320,
      imageHeight: 240,
      inputKinds: ["image"],
      facts: [],
    },
    {
      files: [],
      fileKinds: [],
      imagePath: "C:/tests/image.jpg",
      imageWidth: 320,
      imageHeight: 240,
      inputKinds: ["image"],
      facts: [],
    },
  ])(
    "pasting $inputKinds refreshes matching automatically with actual file kinds",
    async (sample) => {
      app.unmount();
      mocks.clipboardRead.mockResolvedValue({
        revision: 42,
        text: null,
        html: null,
        rtf: null,
        fileTokens: [],
        imagePath: null,
        imageThumbPath: null,
        ...sample,
      });
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(300);
      expect(mocks.search).toHaveBeenLastCalledWith(
        expect.objectContaining({
          capsule: expect.objectContaining({
            items: expect.arrayContaining([
              expect.objectContaining(
                sample.imagePath
                  ? { kind: "image", path: sample.imagePath, width: 320, height: 240 }
                  : { kind: "files", paths: sample.files, kinds: sample.fileKinds },
              ),
            ]),
          }),
        }),
      );
    },
  );

  it("retains pasted input across queries and supports Backspace and repaste", async () => {
    app.unmount();
    mocks.clipboardRead.mockResolvedValue({
      revision: 99,
      files: [],
      fileTokens: [],
      fileKinds: [],
      text: null,
      html: null,
      imagePath: "C:/tests/retained.png",
      imageThumbPath: null,
      imageWidth: 320,
      imageHeight: 240,
    });
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    const press = async (key: string, options: KeyboardEventInit = {}) => {
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...options }));
      await vi.advanceTimersByTimeAsync(300);
    };
    await press("v", { ctrlKey: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await input("图片匹配");
    await vi.advanceTimersByTimeAsync(300);
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("Backspace");
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("v", { ctrlKey: true });
    await input("");
    await vi.advanceTimersByTimeAsync(300);
    await press("Backspace", { isComposing: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("Backspace");
    expect(root.querySelector('[title="C:/tests/retained.png"]')).toBeNull();
    await press("v", { ctrlKey: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
  });

  it.each([
    { mode: "manual", blocked: false },
    { mode: "automatic", blocked: false },
    { mode: "manual", blocked: true },
    { mode: "automatic", blocked: true },
  ])(
    "$mode / blocked=$blocked: 链接胶囊立即匹配，打开前去掉首尾空白",
    async ({ mode, blocked }) => {
      app.unmount();
      mocks.settings.value.value.showRecent = false;
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      if (blocked) {
        await input("chrome");
        mocks.files.mockRejectedValueOnce(new Error("file index unavailable"));
        mocks.listeners.get("files:indexed")!(undefined);
        await vi.advanceTimersByTimeAsync(0);
      }
      const url = "  https://example.com/articles/clipboard-search?source=sol  ";
      const snapshot: ClipboardSnapshot = {
        revision: 101,
        capturedAt: Date.now(),
        baseline: false,
        text: url,
        html: null,
        rtf: null,
        files: [],
        fileTokens: [],
        imagePath: null,
        imageThumbPath: null,
        imageWidth: null,
        imageHeight: null,
      };
      mocks.candidates.mockClear();
      mocks.clipboardRead.mockResolvedValue(snapshot);
      mocks.clipboardLatest.mockResolvedValue(snapshot);
      if (mode === "manual") {
        root
          .querySelector("input")!
          .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
      } else {
        mocks.listeners.get("window:shown")!(undefined);
      }
      await vi.advanceTimersByTimeAsync(0);
      const open = [...root.querySelectorAll<HTMLElement>('[role="option"]')].find(
        (row) => row.title === "sol:open-url",
      );
      expect(open).toBeDefined();
      expect(mocks.candidates).not.toHaveBeenCalled();
      expect(mocks.command).not.toHaveBeenCalled();
      open!.click();
      await vi.advanceTimersByTimeAsync(0);
      expect(mocks.command).toHaveBeenCalledWith("sol:open-url", url.trim(), expect.any(String));
    },
  );

  it.each([
    { mode: "manual", text: "普通文本" },
    { mode: "automatic", text: "12345" },
    { mode: "manual", text: "  第一行\r\n第二行  " },
    { mode: "manual", text: "  第一行\r\n第二行".repeat(300) + "  " },
    { mode: "automatic", text: "  第一行\r\n第二行".repeat(300) + "  " },
    { mode: "manual", text: "https://?" },
    { mode: "automatic", text: "  https://example.com/保留原文  " },
  ])("$mode: 粘贴文本后按格式匹配宿主指令（$text.length）", async ({ mode, text }) => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    const snapshot: ClipboardSnapshot = {
      revision: 103,
      capturedAt: Date.now(),
      baseline: false,
      text,
      html: null,
      rtf: null,
      files: [],
      fileTokens: [],
      imagePath: null,
      imageThumbPath: null,
      imageWidth: null,
      imageHeight: null,
    };
    mocks.clipboardRead.mockResolvedValue(snapshot);
    mocks.clipboardLatest.mockResolvedValue(snapshot);
    if (mode === "manual") {
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
    } else {
      mocks.listeners.get("window:shown")!(undefined);
    }
    await vi.advanceTimersByTimeAsync(300);
    const rows = [...root.querySelectorAll<HTMLElement>('[role="option"]')];
    if (text.trim() === "https://example.com/保留原文") {
      const openUrl = rows.find((row) => row.title === "sol:open-url");
      expect(openUrl).toBeDefined();
      openUrl!.click();
      await vi.advanceTimersByTimeAsync(0);
      expect(mocks.command).toHaveBeenCalledWith("sol:open-url", text.trim(), expect.any(String));
    } else {
      expect(rows.some((row) => row.title === "sol:open-url")).toBe(false);
    }
  });

  it.each([
    { mode: "manual", displayMode: "list" },
    { mode: "automatic", displayMode: "list" },
    { mode: "manual", displayMode: "aggregate" },
    { mode: "automatic", displayMode: "aggregate" },
  ])(
    "$mode / $displayMode: 图片胶囊无匹配时为空，清除后恢复历史和固定项",
    async ({ mode, displayMode }) => {
      app.unmount();
      mocks.settings.value.value.displayMode = displayMode;
      mocks.usageRecords.push({
        key: "app:chrome.exe\u0000",
        kind: "app",
        title: "Chrome",
        target: "Chrome.exe",
        useCount: 1,
        lastUsedAt: 1,
      });
      mocks.pins.push({
        key: "command:sol:settings",
        kind: "command",
        title: "设置",
        target: "sol:settings",
        args: "",
      });
      mocks.files.mockResolvedValue({
        files: [],
        roots: [],
        count: 0,
        revision: 1,
        indexing: true,
        scannedAt: null,
        error: null,
        truncated: false,
      });
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      const snapshot: ClipboardSnapshot = {
        revision: 102,
        capturedAt: Date.now(),
        baseline: false,
        text: null,
        html: null,
        rtf: null,
        files: [],
        fileTokens: [],
        imagePath: "C:/tests/pasted-image.png",
        imageThumbPath: null,
        imageWidth: 320,
        imageHeight: 240,
      };
      mocks.search.mockClear();
      mocks.clipboardRead.mockResolvedValue(snapshot);
      mocks.clipboardLatest.mockResolvedValue(snapshot);
      if (mode === "manual") {
        root
          .querySelector("input")!
          .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
      } else {
        mocks.listeners.get("window:shown")!(undefined);
      }
      await vi.advanceTimersByTimeAsync(0);
      expect(mocks.search).toHaveBeenCalledWith(
        expect.objectContaining({
          capsule: expect.objectContaining({
            items: [expect.objectContaining({ kind: "image", path: snapshot.imagePath })],
          }),
        }),
      );
      expect(root.textContent).not.toContain("搜索中");
      expect(root.textContent).toContain("暂无可用命令");
      expect(firstRow()).toBeNull();
      expect(root.querySelector('section[aria-label="固定"]')).toBeNull();
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
      await vi.advanceTimersByTimeAsync(0);
      if (displayMode === "aggregate") {
        expect(firstRow()?.textContent).toContain("Chrome");
        expect(root.querySelector('section[aria-label="固定"]')).not.toBeNull();
      } else {
        expect(firstRow()).toBeNull();
        expect(root.querySelector('section[aria-label="固定"]')).toBeNull();
      }
    },
  );

  it("sends launch errors to system notifications without an inline error strip", async () => {
    mocks.launch.mockRejectedValueOnce(new Error("launch unavailable"));
    await input("chrome");
    await vi.advanceTimersByTimeAsync(300);
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("launch unavailable"));
    expect(root.textContent).not.toContain("launch unavailable");
  });

  it("provides the usage deletion menu for list results too", async () => {
    await input("chrome");
    await vi.advanceTimersByTimeAsync(300);
    firstRow()!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    await nextTick();
    expect(
      [...root.querySelectorAll('[role="menuitem"]')].some((item) =>
        item.textContent?.includes("从使用记录删除"),
      ),
    ).toBe(true);
  });

  it("list mode does not show recent history on empty input even when showRecent is enabled", async () => {
    app.unmount();
    mocks.usageRecords.push({
      key: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    });
    mocks.settings.value.value = {
      ...DEFAULT_SETTINGS,
      displayMode: "aggregate",
      showRecent: true,
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()?.textContent).toContain("Chrome");

    mocks.settings.value.value.displayMode = "list";
    await vi.advanceTimersByTimeAsync(0);
    expect(results()).toBeNull();
    expect(firstRow()).toBeNull();
  });

  it("aggregate: deletes usage, preserves history on failure and keeps the app searchable", async () => {
    const displayMode = "aggregate";
    mocks.usageRecords.push({
      key: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    });
    app.unmount();
    mocks.settings.value = {
      value: { ...DEFAULT_SETTINGS, displayMode },
      revision: 1,
      diagnostics: [],
      hotkey: { accelerator: "Alt+Space", registered: true, error: null },
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    firstRow()!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    await nextTick();
    const remove = () =>
      [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((item) =>
        item.textContent?.includes("从使用记录删除"),
      )!;
    mocks.removeUsage.mockRejectedValueOnce(new Error("delete failed"));
    remove().click();
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()!.textContent).toContain("Chrome");
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("delete failed"));
    expect(root.textContent).not.toContain("delete failed");
    remove().click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.removeUsage).toHaveBeenLastCalledWith("app:chrome.exe\u0000");
    expect(firstRow()).toBeNull();
    await input("chrome");
    await vi.advanceTimersByTimeAsync(300);
    expect(firstRow()!.textContent).toContain("Chrome");
  });

  it("automatically updates results for the current query after installs and uninstalls", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(300);
    mocks.listeners.get("apps:indexed")!(indexSnapshot(["Calculator", "CoolApp"], 2));
    await vi.advanceTimersByTimeAsync(300);
    const titles = () =>
      [...root.querySelectorAll<HTMLElement>('[role="option"]')].map((row) => row.title);
    expect(titles()).toContain("CoolApp.exe");
    expect(titles()).not.toContain("Chrome.exe");
    expect(root.querySelector("input")!.value).toBe("c");
    mocks.listeners.get("apps:indexed")!(indexSnapshot(["Chrome"], 1));
    await vi.advanceTimersByTimeAsync(300);
    expect(titles()).toContain("CoolApp.exe");
    expect(titles()).not.toContain("Chrome.exe");
  });

  it("subscribes before loading so an automatic update cannot be lost or overwritten by an old snapshot", async () => {
    app.unmount();
    let resolve!: (snapshot: ReturnType<typeof indexSnapshot>) => void;
    mocks.list.mockReturnValue(
      new Promise<ReturnType<typeof indexSnapshot>>((done) => {
        resolve = done;
      }),
    );
    app = createApp(SearchPanel, { active: false });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.listeners.has("apps:indexed")).toBe(true);
    mocks.listeners.get("apps:indexed")!(indexSnapshot(["NewApp"], 3));
    resolve(indexSnapshot(["OldApp"], 2));
    await vi.advanceTimersByTimeAsync(0);
    await input("new");
    await vi.advanceTimersByTimeAsync(300);
    expect(firstRow()?.title).toBe("NewApp.exe");
  });

  it("防抖期间保留上次结果，禁止执行旧结果，停输后再切换", async () => {
    await input("chrome");
    mocks.candidates.mockClear();
    await input("calculator", false);
    await vi.advanceTimersByTimeAsync(149);
    expect(firstRow()?.title).toBe("Chrome.exe");
    expect(root.textContent).not.toContain("正在搜索");
    expect(mocks.candidates).not.toHaveBeenCalled();
    firstRow()!.click();
    await nextTick();
    expect(mocks.launch).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(firstRow()?.title).toBe("Calculator.exe");
    expect(mocks.candidates).toHaveBeenCalledTimes(1);
  });

  it("连续输入只在停顿 150ms 后查询一次数据库", async () => {
    mocks.candidates.mockClear();
    await input("c", false);
    await vi.advanceTimersByTimeAsync(60);
    await input("ch", false);
    await vi.advanceTimersByTimeAsync(60);
    await input("chrome", false);
    await vi.advanceTimersByTimeAsync(149);
    expect(mocks.candidates).not.toHaveBeenCalled();
    expect(firstRow()).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.candidates).toHaveBeenCalledExactlyOnceWith("chrome", "chrome", expect.any(Array));
    expect(firstRow()?.title).toBe("Chrome.exe");
  });

  it("加载失败移除旧应用，恢复后重新查询", async () => {
    await input("chrome");
    expect(firstRow()?.title).toBe("Chrome.exe");
    mocks.files.mockRejectedValueOnce(new Error("scan failed"));
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()).toBeNull();
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await nextTick();
    expect(mocks.launch).not.toHaveBeenCalled();
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(300);
    expect(firstRow()?.title).toBe("Chrome.exe");
  });

  it("clears immediately, cancels a pending search and keeps list mode collapsed", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(300);
    await vi.advanceTimersByTimeAsync(0);
    mocks.settings.value.value.showRecent = false;
    await input("chrome", false);
    await input("");
    expect(results()).toBeNull();
    await vi.advanceTimersByTimeAsync(300);
    expect(results()).toBeNull();
    expect(callsFor("chrome")).toHaveLength(0);
  });

  it("types into search when focus is outside the input", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("c");
    await vi.advanceTimersByTimeAsync(300);
    await vi.advanceTimersByTimeAsync(0);
    const row = firstRow()!;
    row.dispatchEvent(new KeyboardEvent("keydown", { key: "x", bubbles: true }));
    await nextTick();
    expect(root.querySelector("input")!.value).toBe("cx");
  });

  it.each(["list", "aggregate"])(
    "%s: only aggregate mode displays pinned results",
    async (displayMode) => {
      setPinnedFixture(
        "sol.pinned-results",
        JSON.stringify([
          {
            id: "command:sol:toggle-display",
            kind: "command",
            title: "Pinned Command",
            subtitle: null,
            target: "sol:toggle-display",
            section: "commands",
            score: 0,
            useCount: 0,
            lastUsedAt: null,
            appId: null,
            commandId: "sol:toggle-display",
          },
        ]),
      );
      app.unmount();
      mocks.settings.value = {
        value: { ...DEFAULT_SETTINGS, displayMode },
        revision: 1,
        diagnostics: [],
        hotkey: { accelerator: "Alt+Space", registered: true, error: null },
      };
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      await nextTick();
      if (displayMode === "aggregate") {
        expect(root.textContent).toContain("固定");
        expect(root.textContent).toContain("切换展示模式");
      } else {
        expect(root.textContent).not.toContain("固定");
        expect(root.textContent).not.toContain("Pinned Command");
      }
      await input("切换展示");
      await vi.advanceTimersByTimeAsync(300);
      expect(root.querySelector('section[aria-label="固定"]')).toBeNull();
      if (displayMode === "aggregate") {
        expect(root.querySelector('section[aria-label="最佳匹配"]')).not.toBeNull();
        expect(root.querySelector('section[aria-label="命令"]')).not.toBeNull();
      } else {
        expect(firstRow()).not.toBeNull();
        expect(root.querySelectorAll('[role="listbox"] p')).toHaveLength(0);
        firstRow()!.dispatchEvent(
          new MouseEvent("contextmenu", { bubbles: true, cancelable: true }),
        );
        await nextTick();
        const menu = [...root.querySelectorAll('[role="menuitem"]')].map(
          (item) => item.textContent,
        );
        expect(menu.some((label) => label?.includes("固定"))).toBe(false);
        expect(menu.some((label) => label?.includes("从使用记录删除"))).toBe(true);
      }
    },
  );

  it("shows a pinned app in recent history too and refreshes its icon id from the index", async () => {
    app.unmount();
    const pinned = {
      id: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      appId: "outdated",
      section: "apps",
      score: 0,
      useCount: 1,
      lastUsedAt: 1,
    };
    setPinnedFixture("sol.pinned-results", JSON.stringify([pinned]));
    mocks.usageRecords.push({
      key: pinned.id,
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    });
    mocks.settings.value.value.displayMode = "aggregate";
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.querySelector('section[aria-label="最近使用"]')?.textContent).toContain("Chrome");
    const pinnedIcon = () => root.querySelector('section[aria-label="固定"] [data-app-id]');
    expect(pinnedIcon()?.getAttribute("data-app-id")).toBe("Chrome");
    const updated = indexSnapshot(["Chrome"], 2);
    updated.apps[0]!.id = "fresh-index-id";
    mocks.listeners.get("apps:indexed")!(updated);
    await vi.advanceTimersByTimeAsync(300);
    expect(pinnedIcon()?.getAttribute("data-app-id")).toBe("fresh-index-id");
  });

  it("navigates collapsed and expanded groups with the screenshot down-key path", async () => {
    mocks.usageRecords.push(
      ...Array.from({ length: 10 }, (_, index) => ({
        key: "app:item-" + index,
        kind: "app",
        title: "Item " + index,
        target: "item-" + index,
        useCount: 1,
        lastUsedAt: 100 - index,
      })),
    );
    setPinnedFixture(
      "sol.pinned-results",
      JSON.stringify([
        {
          id: "command:wechat",
          kind: "command",
          title: "WeChat",
          subtitle: null,
          target: "wechat",
          section: "commands",
          score: 0,
          useCount: 0,
          lastUsedAt: null,
          appId: null,
          commandId: "wechat",
        },
      ]),
    );
    app.unmount();
    mocks.settings.value = {
      value: { ...DEFAULT_SETTINGS, displayMode: "aggregate" },
      revision: 1,
      diagnostics: [],
      hotkey: { accelerator: "Alt+Space", registered: true, error: null },
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();
    const selected = () => root.querySelector<HTMLElement>('[aria-selected="true"]')?.id;
    const press = async (key: string) => {
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
      await nextTick();
    };
    await press("ArrowLeft");
    expect(selected()).toBe("sol-result-7");
    await press("ArrowRight");
    expect(selected()).toBe("sol-result-0");
    await press("ArrowDown");
    expect(selected()).toBe("sol-result-10");
    await press("ArrowLeft");
    expect(selected()).toBe("sol-result-10");
    await press("ArrowDown");
    expect(selected()).toBe("sol-result-0");
    root.querySelector<HTMLButtonElement>('button[aria-expanded="false"]')!.click();
    await nextTick();
    await press("ArrowLeft");
    expect(selected()).toBe("sol-result-9");
    await press("ArrowRight");
    expect(selected()).toBe("sol-result-0");
    for (let i = 0; i < 6; i++) await press("ArrowRight");
    for (const expected of [9, 10, 0, 8, 10, 0]) {
      await press("ArrowDown");
      expect(selected()).toBe("sol-result-" + expected);
    }
    for (let i = 0; i < 9; i++) await press("ArrowRight");
    expect(selected()).toBe("sol-result-9");
    root.querySelector<HTMLButtonElement>('button[aria-expanded="true"]')!.click();
    await nextTick();
    await nextTick();
    expect(root.querySelectorAll('[aria-selected="true"]')).toHaveLength(1);
    expect(root.querySelectorAll('[role="option"]')).toHaveLength(9);
  });

  it("shows best and source occurrences independently and hides pins while searching", async () => {
    app.unmount();
    mocks.settings.value = {
      value: { ...DEFAULT_SETTINGS, displayMode: "aggregate" },
      revision: 1,
      diagnostics: [],
      hotkey: { accelerator: "Alt+Space", registered: true, error: null },
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("chrome");
    await vi.advanceTimersByTimeAsync(300);
    expect(root.querySelector('section[aria-label="最佳匹配"]')).not.toBeNull();
    expect(root.querySelector('section[aria-label="固定"]')).toBeNull();
    const cards = [...root.querySelectorAll<HTMLElement>('[role="option"]')];
    expect(cards).toHaveLength(2);
    expect(new Set(cards.map((card) => card.id)).size).toBe(2);
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    await nextTick();
    expect(root.querySelectorAll('[aria-selected="true"]')).toHaveLength(1);
    expect(cards[1]!.getAttribute("aria-selected")).toBe("true");
    cards[1]!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.launch).toHaveBeenCalledWith("Chrome");
  });

  it("lets the host route Escape to an active overlay before hiding Sol", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(mocks.hide).not.toHaveBeenCalled();
    expect(mocks.escape).toHaveBeenCalledOnce();
  });

  it("ignores repeated Escape after returning from settings", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", repeat: true, bubbles: true }));
    expect(mocks.escape).not.toHaveBeenCalled();
    expect(mocks.hide).not.toHaveBeenCalled();
  });

  it("resolves recent app ids so aggregate cards can request real icons", async () => {
    mocks.usageRecords.push({
      key: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    });
    app.unmount();
    mocks.settings.value = {
      value: { ...DEFAULT_SETTINGS, displayMode: "aggregate" },
      revision: 1,
      diagnostics: [],
      hotkey: { accelerator: "Alt+Space", registered: true, error: null },
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();

    const lastSearch = mocks.search.mock.calls.at(-1)?.[0] as {
      query?: string;
      apps?: unknown[];
    };
    expect(lastSearch.query).toBe("");
    expect(lastSearch.apps).toHaveLength(2);
    expect(firstRow()?.title).toContain("Chrome.exe");

    await input("zzzz");
    await vi.advanceTimersByTimeAsync(300);
    await nextTick();
    expect(firstRow()).toBeNull();
    expect(root.querySelector('section[aria-label="最佳匹配"]')).toBeNull();

    await input("");
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();
    expect(firstRow()?.title).toContain("Chrome.exe");
  });

  it("keeps aggregate card subtitles out of the card body and only in tooltips", async () => {
    mocks.usageRecords.push({
      key: "app:chrome.exe\u0000",
      kind: "app",
      title: "Chrome",
      target: "Chrome.exe",
      useCount: 1,
      lastUsedAt: 1,
    });
    app.unmount();
    mocks.settings.value = {
      value: { ...DEFAULT_SETTINGS, displayMode: "aggregate", showResultPath: true },
      revision: 1,
      diagnostics: [],
      hotkey: { accelerator: "Alt+Space", registered: true, error: null },
    };
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();
    // 卡片副标题会压成 0 高却仍占间距，导致同行图标错位；路径只走悬停提示。
    expect(firstRow()?.textContent).not.toContain("Chrome.exe");
    expect(firstRow()?.title).toContain("Chrome.exe");

    mocks.settings.value.value.showResultPath = false;
    await nextTick();
    expect(firstRow()?.textContent).not.toContain("Chrome.exe");
    expect(firstRow()?.title).not.toContain("Chrome.exe");
  });
});
