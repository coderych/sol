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
  files: vi.fn(),
  pins: [] as any[],
  pinSet: vi.fn(),
  listeners: new Map<string, (payload: unknown) => void>(),
  settings: null as any,
  usageRecords: [] as unknown[],
  hide: vi.fn(),
  removeUsage: vi.fn(),
  notify: vi.fn().mockResolvedValue(undefined),
  geometry: vi.fn().mockResolvedValue(420),
  command: vi.fn().mockResolvedValue(undefined),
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
    pinnedList: async () => mocks.pins,
    pinnedSet: mocks.pinSet,
    usageRemove: mocks.removeUsage,
    notifyError: mocks.notify,
    filesState: mocks.files,
    filesRescan: mocks.files,
    commandsRun: mocks.command,
    windowSetSize: async () => {},
    windowSearchGeometry: mocks.geometry,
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

it("uses the current work area budget without a minimum height and ignores late geometry", async () => {
  app.unmount();
  mocks.settings.value.value.displayMode = "aggregate";
  app = createApp(SearchPanel, { active: true });
  app.mount(root);
  await vi.advanceTimersByTimeAsync(0);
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
  mocks.command.mockReset().mockResolvedValue(undefined);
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
});

describe("搜索快照与输入", () => {
  it("Provider 和宿主执行保留查询原文的前后空白", async () => {
    const raw = "  user@example.com  ";
    await input(raw);
    expect(callsFor(raw)).toHaveLength(1);
    expect(firstRow()?.textContent).toContain("复制文本");
    firstRow()!.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.command).toHaveBeenCalledWith("sol:copy-text", raw, expect.any(String));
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
  it("文件快照迟到时不能覆盖新索引，查询复用完整快照", async () => {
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

  it("首次扫描显示加载，不把加载或失败当作无匹配", async () => {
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
    await input("unknown");
    expect(firstRow()).toBeNull();
    expect(root.textContent).not.toContain("未找到匹配结果");
    mocks.files.mockRejectedValueOnce(new Error("file access failed"));
    mocks.listeners.get("files:indexed")!(undefined);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.textContent).not.toContain("未找到匹配结果");
    expect(root.textContent).toContain("重试");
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
      await vi.advanceTimersByTimeAsync(120);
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
      await vi.advanceTimersByTimeAsync(120);
    };
    await press("v", { ctrlKey: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await input("图片匹配");
    await vi.advanceTimersByTimeAsync(120);
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("Backspace");
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("v", { ctrlKey: true });
    await input("");
    await vi.advanceTimersByTimeAsync(120);
    await press("Backspace", { isComposing: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
    await press("Backspace");
    expect(root.querySelector('[title="C:/tests/retained.png"]')).toBeNull();
    await press("v", { ctrlKey: true });
    expect(root.querySelector('[title="C:/tests/retained.png"]')).not.toBeNull();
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

  it("查询在下一次渲染完成，不等待定时器或发起 IPC", async () => {
    const calls = mocks.files.mock.calls.length;
    await input("ch");
    expect(callsFor("ch")).toHaveLength(1);
    expect(firstRow()?.title).toContain("Chrome.exe");
    await input("cal");
    expect(firstRow()?.title).toBe("Calculator.exe");
    expect(mocks.files).toHaveBeenCalledTimes(calls);
  });

  it("加载失败移除旧结果并禁止执行，恢复后重新查询", async () => {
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
    await vi.advanceTimersByTimeAsync(0);
    expect(firstRow()?.title).toBe("Chrome.exe");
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
    expect(callsFor("chrome").length).toBeGreaterThan(0);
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
