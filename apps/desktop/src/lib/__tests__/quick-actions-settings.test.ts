// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, reactive, type App } from "vue";
import { DEFAULT_SETTINGS, type SolSettings } from "@sol/core";
import QuickActionsSettings from "../../components/settings/QuickActionsSettings.vue";

const mocks = vi.hoisted(() => ({
  candidates: vi.fn(async () => ({ apps: [], files: [] })),
  plugins: vi.fn(async () => [] as any[]),
}));

vi.mock("@/lib/host", () => ({
  asHostError: (cause: unknown) => ({ message: String(cause) }),
  host: {
    searchCandidates: mocks.candidates,
    appsList: async () => ({ apps: [], count: 0 }),
    pluginsCommands: mocks.plugins,
    usageList: async () => [],
    hotkeySetRecording: async () => false,
    filesState: async () => ({ files: [], revision: 0, indexing: false, error: null }),
    appsIcon: async () => null,
  },
  listenHost: async () => () => {},
}));
vi.mock("@sol/ui", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@sol/ui")>()),
  Button: { template: "<button><slot /></button>" },
  ScrollArea: { template: "<div><slot /></div>" },
  Input: {
    props: ["modelValue"],
    emits: ["update:modelValue"],
    template: `<input :value="modelValue" @input="$emit('update:modelValue', $event.target.value)" />`,
  },
  Switch: {
    props: ["modelValue"],
    emits: ["update:modelValue"],
    template: `<button role="switch" @click="$emit('update:modelValue', !modelValue)" />`,
  },
}));

let app: App;
let root: HTMLDivElement;
afterEach(() => {
  app.unmount();
  root.remove();
  vi.useRealTimers();
  mocks.plugins.mockResolvedValue([]);
});

describe("quick action changes", () => {
  it("searches content-only plugin commands by name and rejects pending old options", async () => {
    vi.useFakeTimers();
    const id = "com.example.tools:search:a";
    mocks.plugins.mockResolvedValue([
      { id, pluginId: "com.example.tools", name: "A 搜索", matches: [{ type: "text" }] },
    ]);
    const draft = reactive(structuredClone(DEFAULT_SETTINGS));
    const commit = vi.fn();
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, { active: true, draft, onCommit: commit });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    const field = root.querySelector("input")!;
    field.focus();
    await nextTick();
    field.value = "A 搜索";
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await nextTick();
    const old = [...root.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((button) =>
      button.textContent?.includes("A 搜索"),
    )!;
    expect(old.disabled).toBe(true);
    old.click();
    expect(commit).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(150);
    const options = root.querySelectorAll<HTMLButtonElement>('[role="option"]');
    expect(options).toHaveLength(1);
    expect(options[0]!.disabled).toBe(false);
    options[0]!.click();
    await nextTick();
    expect(draft.quickActions[0]!.commandId).toBe(id);
    expect(draft.quickActions[0]!.query).toBeNull();
    expect(root.querySelector('input[placeholder="搜索内容"]')).toBeNull();
    expect(commit).toHaveBeenCalledOnce();
  });
  it("仅带入搜索内容动作显示搜索内容输入框，插件指令不显示第二输入框", async () => {
    const id = "com.sol.clipboard:history";
    mocks.plugins.mockResolvedValue([
      { id, pluginId: "com.sol.clipboard", name: "剪贴板历史", matches: [] },
    ]);
    const draft = reactive(structuredClone(DEFAULT_SETTINGS));
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, { active: true, draft });
    app.mount(root);
    await new Promise((resolve) => setTimeout(resolve, 0));
    const picker = root.querySelector("input")!;
    picker.focus();
    await nextTick();
    [...root.querySelectorAll<HTMLButtonElement>('[role="option"]')]
      .find((button) => button.textContent?.includes("带入搜索内容"))!
      .click();
    await nextTick();
    expect(draft.quickActions[0]!.kind).toBe("search");
    expect(root.querySelector('input[placeholder="搜索内容"]')).not.toBeNull();

    picker.blur();
    picker.focus();
    await nextTick();
    [...root.querySelectorAll<HTMLButtonElement>('[role="option"]')]
      .find((button) => button.textContent?.includes("剪贴板历史"))!
      .click();
    await nextTick();
    expect(draft.quickActions[0]!.kind).toBe("command");
    expect(draft.quickActions[0]!.commandId).toBe(id);
    expect(draft.quickActions[0]!.query).toBeNull();
    expect(root.querySelector('input[placeholder="搜索内容"]')).toBeNull();
  });
  it("插件指令目标显示插件提供的图标", async () => {
    const id = "com.example.search:google";
    mocks.plugins.mockResolvedValue([
      {
        id,
        pluginId: "com.example.search",
        name: "使用 Google 搜索",
        iconUrl: "/plugin-icons/google.svg",
        matches: [],
      },
    ]);
    const draft = reactive(structuredClone(DEFAULT_SETTINGS));
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, { active: true, draft });
    app.mount(root);
    await new Promise((resolve) => setTimeout(resolve, 0));
    root.querySelector("input")!.focus();
    await nextTick();
    const option = [...root.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((button) =>
      button.textContent?.includes("使用 Google 搜索"),
    )!;
    expect(option).toBeDefined();
    expect(option.querySelector("img")?.getAttribute("src")).toBe("/plugin-icons/google.svg");
  });

  it("debounces target queries and cancels the pending query when cleared", async () => {
    vi.useFakeTimers();
    const draft = reactive(structuredClone(DEFAULT_SETTINGS));
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, { active: true, draft });
    app.mount(root);
    await vi.advanceTimersByTimeAsync(0);
    mocks.candidates.mockClear();
    const field = root.querySelector("input")!;
    field.focus();
    await nextTick();
    const initialOptions = [...root.querySelectorAll('[role="option"]')].map(
      (row) => row.textContent,
    );
    const type = async (value: string) => {
      field.value = value;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      await nextTick();
    };
    await type("c");
    await vi.advanceTimersByTimeAsync(60);
    await type("chrome");
    await vi.advanceTimersByTimeAsync(149);
    expect(mocks.candidates).not.toHaveBeenCalled();
    expect([...root.querySelectorAll('[role="option"]')].map((row) => row.textContent)).toEqual(
      initialOptions,
    );
    expect(initialOptions.length).toBeGreaterThan(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.candidates).toHaveBeenCalledExactlyOnceWith("chrome", "chrome", []);
    expect(root.querySelectorAll('[role="option"]')).toHaveLength(0);
    mocks.candidates.mockClear();
    await type("calculator");
    await type("");
    expect(mocks.candidates).toHaveBeenCalledExactlyOnceWith("", "", []);
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.candidates).toHaveBeenCalledTimes(1);
  });

  it("uses arrows and Enter to choose a target without executing IME selection", async () => {
    const draft = reactive(structuredClone(DEFAULT_SETTINGS));
    const commit = vi.fn();
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, { active: true, draft, onCommit: commit });
    app.mount(root);
    const input = root.querySelector("input")!;
    input.focus();
    await nextTick();
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true }),
    );
    expect(commit).not.toHaveBeenCalled();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    await nextTick();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(draft.quickActions[0]!.kind).toBe("settings");
    expect(commit).toHaveBeenCalledOnce();
  });
  it("commits a selected target immediately, and commits enabling and removing actions", async () => {
    const draft = reactive<SolSettings>({
      ...structuredClone(DEFAULT_SETTINGS),
      quickActions: [
        {
          id: "qa",
          accelerator: "Ctrl+Alt+1",
          kind: "settings",
          commandId: null,
          query: null,
          target: null,
          title: null,
          enabled: true,
        },
      ],
    });
    const committed: SolSettings[] = [];
    root = document.createElement("div");
    document.body.append(root);
    app = createApp(QuickActionsSettings, {
      active: true,
      draft,
      onCommit: () => committed.push(JSON.parse(JSON.stringify(draft))),
    });
    app.mount(root);
    await nextTick();
    expect(root.querySelector('[data-slot="table"]')).not.toBeNull();
    expect(root.querySelectorAll('thead [data-slot="table-head"]')).toHaveLength(4);
    expect(root.querySelectorAll('tbody [data-slot="table-row"]')).toHaveLength(1);
    for (const label of ["快捷键", "动作目标", "启用", "操作"]) {
      expect(root.textContent).toContain(label);
    }
    root.querySelector("input")!.focus();
    await nextTick();
    [...root.querySelectorAll<HTMLButtonElement>('[role="option"]')]
      .find((button) => button.textContent?.includes("切换展示模式"))!
      .click();
    expect(committed[0]!.quickActions[0]!.kind).toBe("toggle-display");
    await nextTick();
    root.querySelector<HTMLButtonElement>('[role="switch"]')!.click();
    expect(committed[1]!.quickActions[0]!.enabled).toBe(false);
    root.querySelector<HTMLButtonElement>('[aria-label="移除快捷动作"]')!.click();
    expect(committed[2]!.quickActions).toEqual([]);
  });
});
