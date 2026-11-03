// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, type App } from "vue";
import { DEFAULT_SETTINGS, type SolSettings } from "@sol/core";
import SettingsPanel from "../../components/SettingsPanel.vue";

const mocks = vi.hoisted(() => ({
  open: vi.fn(),
  control: vi.fn(),
  back: vi.fn(),
  save: vi.fn(),
  snapshot: null as any,
  listeners: new Map<string, () => void>(),
}));
vi.mock("@/lib/host", () => ({
  host: {
    windowOpenSettings: mocks.open,
    windowControl: mocks.control,
    windowSetSize: async () => {},
    hotkeySetRecording: async () => false,
  },
  listenHost: async (name: string, handler: () => void) => {
    mocks.listeners.set(name, handler);
    return () => mocks.listeners.delete(name);
  },
  asHostError: (error: Error) => ({ message: error.message }),
}));
vi.mock("@/composables/use-i18n", () => ({
  useI18n: () => ({ t: (key: string) => key, setLanguage: () => {} }),
  matchesTranslations: () => true,
}));
vi.mock("@/composables/use-theme", () => ({ setThemeMode: () => {} }));
vi.mock("@/composables/use-settings", async () => {
  const { ref } = await import("vue");
  const { DEFAULT_SETTINGS } = await import("@sol/core");
  mocks.snapshot = ref({ value: { ...DEFAULT_SETTINGS }, revision: 3, diagnostics: [] });
  return {
    useSettings: () => ({
      snapshot: mocks.snapshot,
      loading: ref(false),
      error: ref(null),
      ensureLoaded: async () => {},
      save: mocks.save,
    }),
  };
});
vi.mock("@/components/AppHeader.vue", async () => {
  const { useHeaderContext } = await import("../header-context.js");
  return {
    default: {
      setup: () => ({ controller: useHeaderContext() }),
      methods: { focusSearch() {} },
      template: `<div><input data-header-search :value="controller.context.value.subInput.value" @input="controller.subInput($event.target.value, false)"/><button data-separate @click="controller.action('separate')"/><button data-attach @click="controller.action('attach')"/><button data-close @click="controller.action('window:close')"/></div>`,
    },
  };
});
vi.mock("@/components/settings/GeneralSettings.vue", () => ({ default: { render: () => null } }));
vi.mock("@/components/settings/ShortcutSettings.vue", () => ({
  default: {
    props: ["draft"],
    emits: ["commit"],
    template: `<div>
      <button data-toggle @click="draft.quickActions[0].kind = 'toggle-display'; $emit('commit')">{{ draft.quickActions[0].kind }}</button>
      <button data-show @click="draft.quickActions[0].kind = 'show'; $emit('commit')" />
    </div>`,
  },
}));
vi.mock("@/components/settings/AboutSettings.vue", () => ({ default: { render: () => null } }));
vi.mock("@sol/ui", () => ({
  ScrollArea: { template: "<div><slot /></div>" },
  Button: { template: "<button><slot /></button>" },
}));

let app: App;
let root: HTMLDivElement;
beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.open.mockResolvedValue(undefined);
  mocks.control.mockResolvedValue(undefined);
  mocks.snapshot.value = {
    value: {
      ...structuredClone(DEFAULT_SETTINGS),
      quickActions: [
        {
          id: "settings",
          accelerator: "Ctrl+Alt+1",
          kind: "settings",
          commandId: null,
          query: null,
          target: null,
          title: null,
          enabled: true,
        },
      ],
    },
    revision: 3,
    diagnostics: [],
  };
  mocks.save.mockImplementation(async (value: SolSettings, revision: number) => {
    const next = { value: structuredClone(value), revision: revision + 1, diagnostics: [] };
    mocks.snapshot.value = next;
    return next;
  });
  root = document.createElement("div");
  document.body.append(root);
});
afterEach(() => {
  app.unmount();
  root.remove();
  localStorage.removeItem("sol.settings.transfer");
});

function mount(detached = false, active = false): void {
  app = createApp(SettingsPanel, { active, detached, onBack: mocks.back });
  app.mount(root);
}

describe("settings window separation", () => {
  it.each([false, true])(
    "consumes Escape without hiding the window (detached=%s)",
    async (detached) => {
      mount(detached, true);
      await nextTick();
      const otherHandler = vi.fn();
      document.addEventListener("keydown", otherHandler, true);
      try {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        expect(mocks.back).toHaveBeenCalledTimes(detached ? 0 : 1);
        expect(mocks.control).not.toHaveBeenCalled();
        expect(otherHandler).not.toHaveBeenCalled();
        document.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", repeat: true, bubbles: true }),
        );
        expect(mocks.back).toHaveBeenCalledTimes(detached ? 0 : 1);
      } finally {
        document.removeEventListener("keydown", otherHandler, true);
      }
    },
  );

  it.each(["shortcut", "menu"])(
    "restores the current section after attaching via %s",
    async (entry) => {
      mount(true);
      await vi.waitFor(() => expect(mocks.listeners.has("settings:attach-request")).toBe(true));
      [...root.querySelectorAll<HTMLButtonElement>("nav button")]
        .find((button) => button.textContent?.includes("nav.shortcuts"))!
        .click();
      await nextTick();
      if (entry === "menu") {
        root.querySelector<HTMLButtonElement>("[data-attach]")!.click();
      } else {
        mocks.listeners.get("settings:attach-request")!();
      }
      expect(mocks.control).toHaveBeenCalledWith("settings", "attach");
      expect(JSON.parse(localStorage.getItem("sol.settings.transfer")!).section).toBe("shortcuts");
      app.unmount();
      mount(false, true);
      await nextTick();
      await nextTick();
      expect(root.querySelector('[aria-current="page"]')!.textContent).toContain("nav.shortcuts");
      expect(localStorage.getItem("sol.settings.transfer")).toBeNull();
    },
  );

  async function openShortcuts(): Promise<void> {
    mount();
    await nextTick();
    [...root.querySelectorAll<HTMLButtonElement>("nav button")]
      .find((button) => button.textContent?.includes("nav.shortcuts"))!
      .click();
    await nextTick();
  }

  it("saves a changed quick action immediately without mutating the saved snapshot", async () => {
    await openShortcuts();
    root.querySelector<HTMLButtonElement>("[data-toggle]")!.click();
    expect(mocks.snapshot.value.value.quickActions[0].kind).toBe("settings");
    await nextTick();
    await nextTick();
    expect(mocks.save).toHaveBeenCalledWith(
      expect.objectContaining({
        quickActions: [expect.objectContaining({ kind: "toggle-display" })],
      }),
      3,
    );
    await vi.waitFor(() =>
      expect(mocks.snapshot.value.value.quickActions[0].kind).toBe("toggle-display"),
    );
  });

  it("keeps and saves edits made while the previous save is pending", async () => {
    let finish!: () => void;
    mocks.save.mockImplementationOnce(
      (value: SolSettings, revision: number) =>
        new Promise((resolve) => {
          finish = () => {
            const next = { value, revision: revision + 1, diagnostics: [] };
            mocks.snapshot.value = next;
            resolve(next);
          };
        }),
    );
    await openShortcuts();
    root.querySelector<HTMLButtonElement>("[data-toggle]")!.click();
    await nextTick();
    await nextTick();
    expect(mocks.save).toHaveBeenCalledOnce();
    root.querySelector<HTMLButtonElement>("[data-show]")!.click();
    await nextTick();
    await nextTick();
    expect(mocks.save.mock.calls[0]![0].quickActions[0].kind).toBe("toggle-display");
    finish();
    await vi.waitFor(() => expect(mocks.save).toHaveBeenCalledTimes(2));
    expect(mocks.save.mock.calls[1]![0].quickActions[0].kind).toBe("show");
    expect(mocks.save.mock.calls[1]![1]).toBe(4);
    expect(root.querySelector("[data-toggle]")!.textContent).toBe("show");
  });

  it("transfers the draft and returns the main window to the launcher only after separation succeeds", async () => {
    let finish!: () => void;
    mocks.open.mockReturnValue(
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
    );
    mount();
    root.querySelector<HTMLButtonElement>("[data-separate]")!.click();
    expect(mocks.open).toHaveBeenCalledOnce();
    expect(JSON.parse(localStorage.getItem("sol.settings.transfer")!).revision).toBe(3);
    expect(mocks.back).not.toHaveBeenCalled();
    finish();
    await vi.waitFor(() => expect(mocks.back).toHaveBeenCalledOnce());
  });

  it("keeps the embedded settings open and displays the error when separation fails", async () => {
    mocks.open.mockRejectedValue(new Error("separation failed"));
    mount();
    root.querySelector<HTMLButtonElement>("[data-separate]")!.click();
    await vi.waitFor(() => expect(root.textContent).toContain("separation failed"));
    expect(mocks.back).not.toHaveBeenCalled();
  });

  it("closes only the detached settings window without navigating the launcher", () => {
    mount(true);
    root.querySelector<HTMLButtonElement>("[data-close]")!.click();
    expect(mocks.control).toHaveBeenCalledWith("settings", "close");
    expect(mocks.back).not.toHaveBeenCalled();
  });
});
