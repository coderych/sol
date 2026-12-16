// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { createApp, nextTick, toRaw, type App } from "vue";
import { DEFAULT_SETTINGS, type SolSettings } from "@sol/core";
import SettingsPanel from "../../components/SettingsPanel.vue";

const mocks = vi.hoisted(() => ({
  open: vi.fn(),
  control: vi.fn(),
  escape: vi.fn(),
  search: vi.fn(),
  save: vi.fn(),
  transferState: null as any,
  snapshot: null as any,
  listeners: new Map<string, (payload?: unknown) => void>(),
}));
vi.mock("@/lib/host", () => ({
  host: {
    workspaceStatus: async () => ({ configured: true, account: null }),
    settingsTransfer: async (target: string, view: unknown) => {
      mocks.transferState = structuredClone(view);
      if (target === "settings") await mocks.open();
      else await mocks.control("settings", "attach");
    },
    settingsTransferGet: async () => {
      const view = mocks.transferState;
      mocks.transferState = null;
      return view;
    },
    windowControl: mocks.control,
    windowEscape: async () => mocks.escape(),
    windowSearch: async () => mocks.search(),
    windowSetSize: async () => {},
    hotkeySetRecording: async () => false,
    schedulesList: async () => [],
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
      template: `<div><span data-header-context>{{ controller.context.value.contextLabel }}</span><input data-header-search :value="controller.context.value.subInput.value" @input="controller.subInput($event.target.value, false)"/><button data-back @click="controller.action('back')"/><button data-separate @click="controller.action('separate')"/><button data-attach @click="controller.action('attach')"/><button data-close @click="controller.action('window:close')"/></div>`,
    },
  };
});
vi.mock("@/components/settings/GeneralSettings.vue", () => ({ default: { render: () => null } }));
vi.mock("@/components/PluginsManager.vue", () => ({
  default: { template: "<div data-plugins-manager />" },
}));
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
vi.mock("@/components/settings/ScheduleSettings.vue", () => ({ default: { render: () => null } }));
vi.mock("@sol/ui", () => ({
  ScrollArea: { template: '<div data-slot="scroll-area-viewport"><slot /></div>' },
  Button: { template: "<button><slot /></button>" },
  Input: { template: "<input />" },
  Dialog: { props: ["open"], template: '<div v-if="open"><slot /></div>' },
  DialogContent: { template: "<div><slot /></div>" },
  DialogHeader: { template: "<div><slot /></div>" },
  DialogTitle: { template: "<h2><slot /></h2>" },
  DialogDescription: { template: "<p><slot /></p>" },
}));

let app: App;
let root: HTMLDivElement;
beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.transferState = null;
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
  app = createApp(SettingsPanel, { active, detached });
  app.mount(root);
}

describe("settings window separation", () => {
  it("keeps the account entry current even outside the sync page", async () => {
    mount(false, true);
    await nextTick();
    const entry = root.querySelector<HTMLButtonElement>("aside > div:last-child button")!;
    await vi.waitFor(() => expect(entry.textContent).toContain("workspace.signIn"));
    mocks.listeners.get("workspace:status")!({
      configured: true,
      account: { id: "member", email: "member@example.test" },
      enabled: true,
      auto: true,
      scopes: ["preferences"],
    });
    await nextTick();
    expect(entry.textContent).toContain("member@example.test");
    // 同步状态已压缩成状态圆点，文案落在 aria-label/title 上。
    expect(entry.querySelector('[role="img"]')?.getAttribute("aria-label")).toBe(
      "workspace.syncOn",
    );
    expect(root.querySelector("[data-header-context]")!.textContent).toBe("nav.general");
  });

  it("标题栏返回沿宿主导航退回上一页", async () => {
    mount(false, true);
    await nextTick();
    root.querySelector<HTMLButtonElement>("[data-back]")!.click();
    expect(mocks.escape).toHaveBeenCalledOnce();
    expect(mocks.search).not.toHaveBeenCalled();
  });

  it.each([false, true])("当前栏目同步到 Header 上下文 (detached=%s)", async (detached) => {
    mount(detached, true);
    await nextTick();
    expect(root.querySelector("[data-header-context]")!.textContent).toBe("nav.general");
    for (const section of ["shortcuts", "schedules", "about", "general"]) {
      [...root.querySelectorAll<HTMLButtonElement>("nav button")]
        .find((button) => button.textContent?.includes(`nav.${section}`))!
        .click();
      await nextTick();
      expect(root.querySelector("[data-header-context]")!.textContent).toBe(`nav.${section}`);
    }
  });

  it("跨窗口恢复搜索词、各栏目滚动位置及未保存草稿", async () => {
    mount(false, true);
    await vi.waitFor(() => expect(mocks.listeners.has("settings:attach-request")).toBe(true));
    const search = root.querySelector<HTMLInputElement>("[data-header-search]")!;
    search.value = "热键";
    search.dispatchEvent(new Event("input"));
    await nextTick();
    const content =
      root.querySelector<HTMLElement>(".sol-settings-content [data-slot='scroll-area-viewport']") ??
      [...root.querySelectorAll<HTMLElement>("[data-slot='scroll-area-viewport']")].at(-1)!;
    content.scrollTop = 180;
    root.querySelector<HTMLButtonElement>("[data-separate]")!.click();
    await vi.waitFor(() => expect(mocks.open).toHaveBeenCalledOnce());
    expect(mocks.transferState.search).toBe("热键");
    expect(mocks.transferState.scrolls.general).toBe(180);
    mocks.transferState.value.placeholder = "尚未保存的草稿";
    app.unmount();
    mount(true, true);
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLInputElement>("[data-header-search]")?.value).toBe("热键"),
    );
    expect(localStorage.getItem("sol.settings.transfer")).toBeNull();
    root.querySelector<HTMLButtonElement>("[data-attach]")!.click();
    await vi.waitFor(() => expect(mocks.transferState?.value.placeholder).toBe("尚未保存的草稿"));
  });
  it.each([false, true])(
    "routes Escape to the host for pop or minimize (detached=%s)",
    async (detached) => {
      mount(detached, true);
      await nextTick();
      const otherHandler = vi.fn();
      document.addEventListener("keydown", otherHandler, true);
      try {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        expect(mocks.escape).toHaveBeenCalledOnce();
        expect(mocks.control).not.toHaveBeenCalled();
        expect(otherHandler).not.toHaveBeenCalled();
        document.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", repeat: true, bubbles: true }),
        );
        expect(mocks.escape).toHaveBeenCalledOnce();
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
      expect(mocks.transferState.section).toBe("shortcuts");
      app.unmount();
      mount(false, true);
      await vi.waitFor(() => expect(mocks.transferState).toBeNull());
      await nextTick();
      expect(root.querySelector('[aria-current="page"]')!.textContent).toContain("nav.shortcuts");
      expect(root.querySelector("[data-header-context]")!.textContent).toBe("nav.shortcuts");
      expect(mocks.transferState).toBeNull();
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

  it.each([false, true])(
    "迟到保存响应不回退较新快照，保留请求期间草稿并阻止覆盖 (edited=%s)",
    async (edited) => {
      let finish!: () => void;
      mocks.save.mockImplementationOnce(
        (value: SolSettings, revision: number) =>
          new Promise((resolve) => {
            finish = () => resolve({ value, revision: revision + 1, diagnostics: [] });
          }),
      );
      await openShortcuts();
      root.querySelector<HTMLButtonElement>("[data-toggle]")!.click();
      await nextTick();
      await nextTick();
      expect(mocks.save).toHaveBeenCalledOnce();
      if (edited) {
        root.querySelector<HTMLButtonElement>("[data-show]")!.click();
        await nextTick();
      }
      mocks.snapshot.value = {
        ...mocks.snapshot.value,
        value: {
          ...structuredClone(toRaw(mocks.snapshot.value.value)),
          placeholder: "另一个窗口的新配置",
        },
        revision: 5,
      };
      await nextTick();
      finish();
      await vi.waitFor(() => {
        expect(root.querySelector("[data-toggle]")!.textContent).toBe(edited ? "show" : "settings");
        if (edited) expect(root.textContent).toContain("settings.conflict");
      });
      expect(mocks.save).toHaveBeenCalledOnce();
      expect(mocks.snapshot.value.revision).toBe(5);
    },
  );

  it("transfers the draft and waits for separation to succeed", async () => {
    let finish!: () => void;
    mocks.open.mockReturnValue(
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
    );
    mount();
    root.querySelector<HTMLButtonElement>("[data-separate]")!.click();
    expect(mocks.open).toHaveBeenCalledOnce();
    expect(mocks.transferState.revision).toBe(3);
    finish();
    await vi.waitFor(() => expect(mocks.transferState?.revision).toBe(3));
  });

  it("keeps the embedded settings open and displays the error when separation fails", async () => {
    mocks.open.mockRejectedValue(new Error("separation failed"));
    mount();
    root.querySelector<HTMLButtonElement>("[data-separate]")!.click();
    await vi.waitFor(() => expect(root.textContent).toContain("separation failed"));
  });

  it("closes only the detached settings window without navigating the launcher", () => {
    mount(true);
    root.querySelector<HTMLButtonElement>("[data-close]")!.click();
    expect(mocks.control).toHaveBeenCalledWith("settings", "close");
  });
});
