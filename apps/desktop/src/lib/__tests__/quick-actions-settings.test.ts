// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, reactive, type App } from "vue";
import { DEFAULT_SETTINGS, type SolSettings } from "@sol/core";
import QuickActionsSettings from "../../components/settings/QuickActionsSettings.vue";

vi.mock("@/lib/host", () => ({
  host: {
    appsList: async () => ({ apps: [] }),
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
});

describe("quick action changes", () => {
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
