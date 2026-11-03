// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import { DEFAULT_SETTINGS } from "@sol/core";
import SearchPanel from "../../components/SearchPanel.vue";

const mocks = vi.hoisted(() => ({
  launch: vi.fn(),
  clipboardRead: vi.fn(),
  clipboardLatest: vi.fn().mockResolvedValue({ baseline: true }),
  search: vi.fn(),
  list: vi.fn(),
  plugins: vi.fn().mockResolvedValue([]),
  runPlugin: vi.fn(),
  matches: vi.fn().mockResolvedValue([]),
  listeners: new Map<string, (payload: unknown) => void>(),
  settings: null as any,
  usageRecords: [] as unknown[],
  hide: vi.fn(),
  removeUsage: vi.fn(),
  notify: vi.fn().mockResolvedValue(undefined),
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
    mocks.listeners.set(event, handler);
    return () => mocks.listeners.delete(event);
  },
  host: {
    appsList: mocks.list,
    appsRescan: () => mocks.list(),
    clipboardLatest: mocks.clipboardLatest,
    clipboardRead: mocks.clipboardRead,
    revokePathToken: async () => {},
    releaseCachedAsset: async () => {},
    usageList: async () => mocks.usageRecords,
    usageRemove: mocks.removeUsage,
    notifyError: mocks.notify,
    filesState: async () => ({
      roots: [],
      count: 0,
      indexing: false,
      revision: 0,
      scannedAt: null,
      error: null,
      truncated: false,
    }),
    filesRescan: async () => ({
      roots: [],
      count: 0,
      indexing: false,
      revision: 0,
      scannedAt: null,
      error: null,
      truncated: false,
    }),
    filesSearch: async () => [],
    commandsRun: async () => {},
    pluginsList: mocks.plugins,
    pluginsMatch: mocks.matches,
    pluginsRun: mocks.runPlugin,
    windowSetSize: async () => {},
    appsLaunch: mocks.launch,
    windowHide: mocks.hide,
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("@/components/EntityIcon.vue", () => ({
  default: { props: ["appId"], template: '<i :data-app-id="appId" />' },
}));
vi.mock("@sol/ui", () => ({
  ScrollArea: { template: "<div><slot /></div>" },
}));

let app: App;
let root: HTMLDivElement;
async function input(value: string): Promise<void> {
  const element = root.querySelector("input")!;
  element.value = value;
  element.dispatchEvent(new Event("input", { bubbles: true }));
  await nextTick();
}
const results = () => root.querySelector<HTMLElement>("#sol-search-results");
const firstRow = () => root.querySelector<HTMLElement>('[role="option"]');
const callsFor = (needle: string) =>
  mocks.search.mock.calls.filter(
    (call) => (call[0] as { query?: string } | undefined)?.query === needle,
  );

function indexSnapshot(names: string[], revision: number) {
  return {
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
  mocks.launch.mockClear();
  mocks.hide.mockClear();
  mocks.notify.mockClear();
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
  mocks.plugins.mockResolvedValue([]);
  mocks.matches.mockClear().mockResolvedValue([]);
  mocks.list.mockResolvedValue(indexSnapshot(["Chrome", "Calculator"], 1));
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
});

describe("search panel debounce", () => {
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
      mocks.matches.mockClear();
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(120);
      expect(mocks.matches).toHaveBeenLastCalledWith(
        expect.objectContaining({
          hasInput: true,
          inputKinds: sample.inputKinds,
          files: sample.facts,
          ...(sample.imagePath
            ? {
                image: {
                  mimeType: sample.imagePath.endsWith(".jpg") ? "image/jpeg" : "image/png",
                  width: 320,
                  height: 240,
                },
              }
            : {}),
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
      await vi.advanceTimersByTimeAsync(120);
    };
    await press("v", { ctrlKey: true });
    expect(mocks.matches).toHaveBeenLastCalledWith(
      expect.objectContaining({ hasInput: true, inputKinds: ["image"] }),
    );
    await input("图片匹配");
    await vi.advanceTimersByTimeAsync(120);
    expect(mocks.matches).toHaveBeenLastCalledWith(
      expect.objectContaining({ query: "图片匹配", hasInput: true }),
    );
    await press("Backspace");
    expect(mocks.matches).toHaveBeenLastCalledWith(expect.objectContaining({ hasInput: true }));
    await press("v", { ctrlKey: true });
    await input("");
    await vi.advanceTimersByTimeAsync(120);
    await press("Backspace", { isComposing: true });
    expect(mocks.matches).toHaveBeenLastCalledWith(expect.objectContaining({ hasInput: true }));
    await press("Backspace");
    expect(root.querySelector('[title="C:/tests/retained.png"]')).toBeNull();
    await press("v", { ctrlKey: true });
    expect(mocks.matches).toHaveBeenLastCalledWith(expect.objectContaining({ hasInput: true }));
  });

  it.each(["action", "view"])(
    "does not automatically paste consumed input after running a %s plugin",
    async (kind) => {
      app.unmount();
      mocks.plugins.mockResolvedValue([
        {
          id: "dev.test",
          name: "测试插件",
          enabled: true,
          iconUrl: null,
          commands: [
            {
              id: "dev.test:inspect",
              pluginId: "dev.test",
              name: "验证输入",
              enabled: true,
              kind,
              keywords: [],
              matches: [{ type: "image" }],
            },
          ],
        },
      ]);
      mocks.matches.mockResolvedValue([{ commandId: "dev.test:inspect", score: 100 }]);
      mocks.runPlugin.mockResolvedValue({ kind, afterSuccess: "keep" });
      mocks.clipboardRead.mockResolvedValue({
        revision: 101,
        files: [],
        fileTokens: [],
        fileKinds: [],
        text: null,
        html: null,
        imagePath: "C:/tests/reusable.png",
        imageThumbPath: null,
        imageWidth: 320,
        imageHeight: 240,
      });
      app = createApp(SearchPanel, { active: true });
      app.mount(root);
      await vi.advanceTimersByTimeAsync(0);
      root
        .querySelector("input")!
        .dispatchEvent(new KeyboardEvent("keydown", { key: "v", ctrlKey: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(120);
      firstRow()!.click();
      await vi.advanceTimersByTimeAsync(120);
      expect(mocks.runPlugin).toHaveBeenLastCalledWith(
        expect.objectContaining({
          commandId: "dev.test:inspect",
          input: expect.objectContaining({ kind: "image" }),
        }),
      );
      expect(root.querySelector('[title="C:/tests/reusable.png"]')).toBeNull();
      mocks.clipboardLatest.mockResolvedValue({
        revision: 101,
        capturedAt: Date.now(),
        baseline: false,
        files: [],
        fileTokens: [],
        fileKinds: [],
        text: null,
        html: null,
        imagePath: "C:/tests/reusable.png",
        imageThumbPath: null,
        imageWidth: 320,
        imageHeight: 240,
      });
      mocks.listeners.get("window:shown")!(undefined);
      await vi.advanceTimersByTimeAsync(120);
      expect(root.querySelector('[title="C:/tests/reusable.png"]')).toBeNull();
      mocks.clipboardLatest.mockResolvedValue({
        revision: 102,
        capturedAt: Date.now(),
        baseline: false,
        files: [],
        fileTokens: [],
        fileKinds: [],
        text: null,
        html: null,
        imagePath: "C:/tests/new-copy.png",
        imageThumbPath: null,
        imageWidth: 320,
        imageHeight: 240,
      });
      mocks.listeners.get("window:shown")!(undefined);
      await vi.advanceTimersByTimeAsync(120);
      expect(root.querySelector('[title="C:/tests/new-copy.png"]')).not.toBeNull();
    },
  );

  it("sends typed text to the host as a text matching fact", async () => {
    await input("192.168.1.1");
    await vi.advanceTimersByTimeAsync(120);
    expect(mocks.matches).toHaveBeenLastCalledWith(
      expect.objectContaining({ query: "192.168.1.1", inputKinds: ["text"], text: "192.168.1.1" }),
    );
  });
  it("uses the current Chinese command name for old plugin history", async () => {
    app.unmount();
    mocks.plugins.mockResolvedValue([
      {
        id: "dev.fixture.action",
        name: "测试 · 动作插件",
        enabled: true,
        iconUrl: null,
        commands: [
          {
            id: "dev.fixture.action:echo",
            pluginId: "dev.fixture.action",
            name: "回显输入",
            enabled: true,
            type: "script",
            keywords: [],
            matches: [],
          },
        ],
      },
    ]);
    mocks.usageRecords.push({
      key: "command:dev.fixture.action:echo",
      kind: "command",
      title: "Echo Input",
      target: "dev.fixture.action:echo",
      useCount: 1,
      lastUsedAt: 1,
    });
    mocks.settings.value.value.displayMode = "aggregate";
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();
    expect(root.textContent).toContain("回显输入");
    expect(root.textContent).not.toContain("Echo Input");
  });
  it("sends launch errors to system notifications without an inline error strip", async () => {
    mocks.launch.mockRejectedValueOnce(new Error("launch unavailable"));
    await input("chrome");
    await vi.advanceTimersByTimeAsync(120);
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.notify).toHaveBeenCalledWith(expect.stringContaining("launch unavailable"));
    expect(root.textContent).not.toContain("launch unavailable");
  });

  it("provides the usage deletion menu for list results too", async () => {
    await input("chrome");
    await vi.advanceTimersByTimeAsync(120);
    firstRow()!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    await nextTick();
    expect(
      [...root.querySelectorAll('[role="menuitem"]')].some((item) =>
        item.textContent?.includes("从使用记录删除"),
      ),
    ).toBe(true);
  });

  it.each(["list", "aggregate"])(
    "%s: deletes usage, preserves history on failure and keeps the app searchable",
    async (displayMode) => {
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
      await vi.advanceTimersByTimeAsync(120);
      expect(firstRow()!.textContent).toContain("Chrome");
    },
  );

  it("automatically updates results for the current query after installs and uninstalls", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(120);
    mocks.listeners.get("apps:indexed")!(indexSnapshot(["Calculator", "CoolApp"], 2));
    await vi.advanceTimersByTimeAsync(120);
    const titles = () =>
      [...root.querySelectorAll<HTMLElement>('[role="option"]')].map((row) => row.title);
    expect(titles()).toContain("CoolApp.exe");
    expect(titles()).not.toContain("Chrome.exe");
    expect(root.querySelector("input")!.value).toBe("c");
    mocks.listeners.get("apps:indexed")!(indexSnapshot(["Chrome"], 1));
    await vi.advanceTimersByTimeAsync(120);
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
    await vi.advanceTimersByTimeAsync(120);
    expect(firstRow()?.title).toBe("NewApp.exe");
  });

  it("waits until 120ms after the last keystroke before searching and expanding", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(80);
    await input("ch");
    await vi.advanceTimersByTimeAsync(119);
    expect(callsFor("ch")).toHaveLength(0);
    expect(firstRow()).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(callsFor("ch")).toHaveLength(1);
    expect(firstRow()?.title).toContain("Chrome.exe");
  });

  it("keeps rows and height stable while typing and blocks launching stale results", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(120);
    await vi.advanceTimersByTimeAsync(0);
    const row = firstRow()!;
    const height = results()!.style.height;
    await input("ca");
    await vi.advanceTimersByTimeAsync(80);
    await input("cal");
    expect(firstRow()).toBe(row);
    expect(results()!.style.height).toEqual(height);
    row.click();
    await nextTick();
    expect(mocks.launch).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(120);
    await vi.advanceTimersByTimeAsync(0);
    expect(callsFor("cal")).toHaveLength(1);
    expect(firstRow()?.title).toBe("Calculator.exe");
  });

  it("clears immediately, cancels a pending search and keeps list mode collapsed", async () => {
    await input("c");
    await vi.advanceTimersByTimeAsync(120);
    await vi.advanceTimersByTimeAsync(0);
    mocks.settings.value.value.showRecent = false;
    await input("chrome");
    await input("");
    expect(results()).toBeNull();
    await vi.advanceTimersByTimeAsync(120);
    expect(results()).toBeNull();
    expect(callsFor("chrome")).toHaveLength(0);
  });

  it("types into search when focus is outside the input", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    await input("c");
    await vi.advanceTimersByTimeAsync(120);
    await vi.advanceTimersByTimeAsync(0);
    const row = firstRow()!;
    row.dispatchEvent(new KeyboardEvent("keydown", { key: "x", bubbles: true }));
    await nextTick();
    expect(root.querySelector("input")!.value).toBe("cx");
  });

  it.each(["list", "aggregate"])(
    "%s: only aggregate mode displays pinned results",
    async (displayMode) => {
      localStorage.setItem(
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
        expect(root.textContent).toContain("Pinned Command");
      } else {
        expect(root.textContent).not.toContain("固定");
        expect(root.textContent).not.toContain("Pinned Command");
      }
      await input("切换展示");
      await vi.advanceTimersByTimeAsync(120);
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
    localStorage.setItem("sol.pinned-results", JSON.stringify([pinned]));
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
    await vi.advanceTimersByTimeAsync(120);
    expect(pinnedIcon()?.getAttribute("data-app-id")).toBe("fresh-index-id");
  });

  it("navigates collapsed and expanded groups with the screenshot down-key path", async () => {
    mocks.usageRecords.push(
      ...Array.from({ length: 10 }, (_, index) => ({
        key: "command:item-" + index,
        kind: "command",
        title: "Item " + index,
        target: "item-" + index,
        useCount: 1,
        lastUsedAt: 100 - index,
      })),
    );
    localStorage.setItem(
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
    await vi.advanceTimersByTimeAsync(120);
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

  it("ignores repeated Escape after returning from settings", async () => {
    app.unmount();
    app = createApp(SearchPanel, { active: true });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    root
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", repeat: true, bubbles: true }));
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
    await vi.advanceTimersByTimeAsync(120);
    await nextTick();
    expect(root.textContent).toContain("未找到匹配结果");

    await input("");
    await vi.advanceTimersByTimeAsync(0);
    await nextTick();
    expect(firstRow()?.title).toContain("Chrome.exe");
  });
});
