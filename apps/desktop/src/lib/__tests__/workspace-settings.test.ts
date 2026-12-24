// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, ref, type App } from "vue";
import TooltipProvider from "../../../../../packages/ui/src/components/ui/tooltip/TooltipProvider.vue";
import WorkspaceLoginDialog from "../../components/settings/WorkspaceLoginDialog.vue";
import WorkspaceSettings from "../../components/settings/WorkspaceSettings.vue";
import type { WorkspaceIssue, WorkspaceOverview, WorkspaceStatus } from "../workspace.js";

const mocks = vi.hoisted(() => ({
  workspaceStatus: vi.fn(),
  workspaceOverview: vi.fn(),
  workspaceSignOut: vi.fn(),
  workspaceAuthenticate: vi.fn(),
  workspaceCancelGithub: vi.fn(),
  workspaceUpdate: vi.fn(),
  workspaceRun: vi.fn(),
  workspacePreparePlugin: vi.fn(),
  workspaceAdoptDevice: vi.fn(),
  workspaceRemoveDevice: vi.fn(),
  pluginsDiscard: vi.fn(),
  showToast: vi.fn(),
}));
vi.mock("@/composables/use-toast", () => ({
  showToast: mocks.showToast,
}));
vi.mock("@/lib/host", () => ({
  host: mocks,
  listenHost: async () => () => {},
  asHostError: (cause: unknown) => cause,
}));

const account: WorkspaceStatus = {
  configured: true,
  account: { id: "member", email: "member@example.test" },
  enabled: false,
  auto: true,
  scopes: ["preferences", "installations", "options", "entries"],
  clipboardFiles: false,
  running: false,
  lastSyncAt: null,
  issues: [],
  issueCount: 0,
  pending: false,
  pendingAreas: [],
  error: null,
};

const overview: WorkspaceOverview = {
  devices: [
    {
      id: "desk",
      name: "Sol Desk",
      platform: "Windows",
      version: "1.2.3",
      current: true,
      lastSeenAt: Date.UTC(2026, 10, 28),
    },
  ],
  usage: {
    payloadBytes: 0,
    imageBytes: 1048576,
    fileBytes: 0,
    attachmentQuota: 1073741824,
    packageBytes: 0,
    clipboardItems: 3,
    imageLimit: 1048576,
    packageLimit: 134217728,
    recordCount: 18,
    deviceRecordCount: 5,
  },
};

let app: App | undefined;
let root: HTMLDivElement;
const flush = async () => {
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
};
function settingsApp(status: () => WorkspaceStatus) {
  return createApp(() =>
    h(TooltipProvider, null, () => h(WorkspaceSettings, { status: status() })),
  );
}
async function mount(status: WorkspaceStatus) {
  mocks.workspaceStatus.mockResolvedValue(status);
  app = settingsApp(() => status);
  app.mount(root);
  await flush();
}

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  mocks.workspaceOverview.mockResolvedValue(overview);
  root = document.createElement("div");
  document.body.append(root);
});
afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
});

const loginOpen = ref(false);
const authenticated = vi.fn();
async function openLogin() {
  loginOpen.value = true;
  if (!app) {
    app = createApp(() =>
      h(WorkspaceLoginDialog, {
        open: loginOpen.value,
        "onUpdate:open": (open: boolean) => {
          loginOpen.value = open;
        },
        onAuthenticated: authenticated,
      }),
    );
    app.mount(root);
  }
  await flush();
  return document.querySelector<HTMLElement>('[role="dialog"]')!;
}

it("cancels only the dismissed GitHub attempt and lets a fresh attempt sign in", async () => {
  const first = Promise.withResolvers<WorkspaceStatus>();
  mocks.workspaceAuthenticate.mockReturnValueOnce(first.promise).mockResolvedValueOnce(account);
  mocks.workspaceCancelGithub.mockResolvedValue(undefined);
  const dialog = await openLogin();
  const github = dialog.querySelector<HTMLButtonElement>("button")!;
  expect(github.textContent).toContain("GitHub");
  github.click();
  await flush();
  const attempt = mocks.workspaceAuthenticate.mock.calls[0]![0].attempt;
  expect(mocks.workspaceAuthenticate).toHaveBeenCalledExactlyOnceWith({
    method: "github",
    attempt: expect.any(String),
  });
  expect(dialog.querySelector('[role="status"]')?.textContent).toContain("GitHub");
  dialog.querySelector<HTMLButtonElement>('[data-slot="dialog-close"]')!.click();
  await flush();
  expect(mocks.workspaceCancelGithub).toHaveBeenCalledExactlyOnceWith(attempt);
  const retry = await openLogin();
  first.resolve(account);
  await flush();
  expect(authenticated).not.toHaveBeenCalled();
  expect(retry.isConnected).toBe(true);
  retry.querySelector<HTMLButtonElement>("button")!.click();
  await flush();
  expect(mocks.workspaceAuthenticate.mock.calls[1]![0].attempt).not.toBe(attempt);
  expect(document.querySelector('[role="dialog"]')).toBeNull();
  expect(authenticated).toHaveBeenCalledExactlyOnceWith(account);
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("shows auth errors inside the dialog and allows retrying GitHub sign-in", async () => {
  mocks.workspaceAuthenticate
    .mockRejectedValueOnce({ message: "Denied" })
    .mockResolvedValueOnce(account);
  const dialog = await openLogin();
  dialog.querySelector<HTMLButtonElement>("button")!.click();
  await flush();
  expect(dialog.querySelector('[role="alert"]')?.textContent).toBe("Denied");
  expect(authenticated).not.toHaveBeenCalled();
  dialog.querySelector<HTMLButtonElement>("button")!.click();
  await flush();
  expect(authenticated).toHaveBeenCalledExactlyOnceWith(account);
});

it("shows the signed-in account and lets it sign out without starting sync", async () => {
  await mount(account);
  expect(root.querySelector("#workspace-identity")?.textContent).toBe("member@example.test");
  mocks.workspaceStatus.mockResolvedValue({ ...account, account: null });
  [...root.querySelectorAll("button")]
    .find((button) => /退出登录|Sign out/.test(button.textContent!))!
    .click();
  await flush();
  expect(mocks.workspaceSignOut).toHaveBeenCalledOnce();
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
  expect(mocks.workspaceUpdate).not.toHaveBeenCalled();
});

it("opens local sync separately from clipboard consent", async () => {
  const active = { ...account, enabled: true };
  mocks.workspaceUpdate.mockResolvedValue(active);
  mocks.workspaceRun.mockResolvedValue(active);
  await mount(account);
  expect(root.querySelector<HTMLButtonElement>("#workspace-clipboard")?.disabled).toBe(false);
  expect(root.querySelector<HTMLButtonElement>("#workspace-clipboard-files")?.disabled).toBe(true);
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
  root.querySelector<HTMLButtonElement>("#workspace-auto")!.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenCalledExactlyOnceWith("member", {
    enabled: true,
    auto: true,
  });
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
  expect(root.querySelector("#workspace-clipboard")?.getAttribute("aria-checked")).toBe("false");
  root.querySelector<HTMLButtonElement>("#workspace-clipboard")!.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenLastCalledWith("member", {
    scope: { area: "clipboard", enabled: true },
  });
});

it("lets a clipboard-enabled device toggle clipboard file sync separately", async () => {
  mocks.workspaceUpdate.mockResolvedValue({
    ...account,
    scopes: [...account.scopes, "clipboard"],
    clipboardFiles: true,
  });
  await mount({ ...account, scopes: [...account.scopes, "clipboard"] });
  const files = root.querySelector<HTMLButtonElement>("#workspace-clipboard-files")!;
  expect(files.disabled).toBe(false);
  files.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenCalledExactlyOnceWith("member", {
    clipboardFiles: true,
  });
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("keeps switches interactive during transfers and saves the latest preference after a slow reply", async () => {
  const saving = Promise.withResolvers<WorkspaceStatus>();
  const noOptions = { ...account, scopes: account.scopes.filter((area) => area !== "options") };
  mocks.workspaceUpdate
    .mockReturnValueOnce(saving.promise)
    .mockResolvedValueOnce(noOptions)
    .mockResolvedValueOnce(noOptions);
  await mount({ ...account, running: true });
  const pref = root.querySelector<HTMLButtonElement>("#workspace-preferences")!;
  const opt = root.querySelector<HTMLButtonElement>("#workspace-options")!;
  pref.click();
  await flush();
  expect(pref.getAttribute("aria-checked")).toBe("false");
  expect(pref.disabled || opt.disabled).toBe(false);
  opt.click();
  await nextTick();
  pref.click();
  await nextTick();
  expect(opt.getAttribute("aria-checked")).toBe("false");
  expect(pref.getAttribute("aria-checked")).toBe("true");
  expect(mocks.workspaceUpdate).toHaveBeenCalledTimes(1);
  saving.resolve({ ...account, scopes: account.scopes.filter((area) => area !== "preferences") });
  await flush();
  expect(mocks.workspaceUpdate.mock.calls).toEqual([
    ["member", { scope: { area: "preferences", enabled: false } }],
    ["member", { scope: { area: "options", enabled: false } }],
    ["member", { scope: { area: "preferences", enabled: true } }],
  ]);
  expect(pref.getAttribute("aria-checked")).toBe("true");
  expect(opt.getAttribute("aria-checked")).toBe("false");
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("rolls back only a failed save and does not add an inline error", async () => {
  const saving = Promise.withResolvers<WorkspaceStatus>();
  mocks.workspaceUpdate.mockReturnValueOnce(saving.promise).mockResolvedValueOnce({
    ...account,
    scopes: account.scopes.filter((area) => area !== "entries"),
  });
  await mount(account);
  const clipboard = root.querySelector<HTMLButtonElement>("#workspace-clipboard")!;
  const entries = root.querySelector<HTMLButtonElement>("#workspace-entries")!;
  clipboard.click();
  await nextTick();
  entries.click();
  await nextTick();
  saving.reject(new Error("fixture save failed"));
  await flush();
  expect(clipboard.getAttribute("aria-checked")).toBe("false");
  expect(entries.getAttribute("aria-checked")).toBe("false");
  expect(root.textContent).not.toContain("fixture save failed");
});

it("can turn off automatic transfers and still sync the selected scopes manually", async () => {
  const manual = { ...account, enabled: true, auto: false };
  mocks.workspaceUpdate.mockResolvedValue(manual);
  mocks.workspaceRun.mockResolvedValue(manual);
  await mount({ ...account, enabled: true });
  root.querySelector<HTMLButtonElement>("#workspace-auto")!.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenLastCalledWith("member", { enabled: true, auto: false });
  root.querySelector<HTMLButtonElement>("#workspace-clipboard")!.click();
  await flush();
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
  [...root.querySelectorAll("button")]
    .find((b) => /立即同步|Sync now/.test(b.textContent!))!
    .click();
  await flush();
  expect(mocks.workspaceRun).toHaveBeenCalledOnce();
});

it("refreshes each card independently and retains its own last good data", async () => {
  mocks.workspaceOverview.mockRejectedValueOnce(new Error("offline"));
  await mount(account);
  const quota = root.querySelector('[aria-labelledby="workspace-quota"]')!;
  const devices = root.querySelector('[aria-label="设备"]')!;
  expect(quota.querySelector<HTMLButtonElement>("button[title]")?.title).toMatch(
    /暂时无法|Could not load/,
  );
  expect(quota.querySelector('[role="alert"]')).toBeNull();
  expect(quota.querySelector(".quota-used")?.textContent).toContain("—");
  expect(quota.textContent).not.toContain("0 B");
  expect(devices.querySelector("li")?.textContent).toMatch(
    /Sol Desk.*(本机|This device).*Windows.*1.2.3/,
  );
  expect(devices.querySelector("time")?.getAttribute("datetime")).toBe("2026-11-28T00:00:00.000Z");
  mocks.workspaceOverview.mockClear();
  devices.querySelector("button")!.click();
  await flush();
  expect(mocks.workspaceOverview).toHaveBeenCalledExactlyOnceWith("member", "devices");
  expect(quota.querySelector<HTMLButtonElement>("button[title]")?.title).toMatch(
    /暂时无法|Could not load/,
  );
  expect(quota.querySelector('[role="alert"]')).toBeNull();
  quota.querySelector<HTMLButtonElement>("button[title]")!.click();
  await flush();
  expect(mocks.workspaceOverview).toHaveBeenLastCalledWith("member", "usage");
  expect(quota.querySelector(".quota-used")?.textContent).toContain("1 MiB");
  mocks.workspaceOverview.mockRejectedValueOnce(new Error("offline"));
  devices.querySelector("button")!.click();
  await flush();
  expect(devices.querySelector("button")?.title).toMatch(/上次读取|last available/);
  expect(devices.textContent).not.toMatch(/上次读取|last available/);
  expect(devices.textContent).toContain("Sol Desk");
  expect(quota.querySelector('[role="alert"]')).toBeNull();
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("clears the previous dashboard on account change, ignoring late responses even after sign-out", async () => {
  const model = ref(account);
  const late = Promise.withResolvers<WorkspaceOverview>();
  const current = Promise.withResolvers<WorkspaceOverview>();
  mocks.workspaceOverview
    .mockResolvedValueOnce(overview)
    .mockResolvedValueOnce(overview)
    .mockReturnValueOnce(late.promise)
    .mockReturnValueOnce(late.promise)
    .mockReturnValue(current.promise);
  app = settingsApp(() => model.value);
  app.mount(root);
  await flush();
  expect(root.textContent).toContain("Sol Desk");
  model.value = { ...account, lastSyncAt: 10 };
  await flush();
  model.value = { ...account, account: { id: "other", email: null } };
  await flush();
  expect(root.textContent).not.toContain("Sol Desk");
  expect(mocks.workspaceOverview.mock.calls).toEqual(
    ["member", "member", "other"].flatMap((id) => [
      [id, "usage"],
      [id, "devices"],
    ]),
  );
  late.resolve(overview);
  await flush();
  expect(root.textContent).not.toContain("Sol Desk");
  model.value = { ...account, account: null };
  await flush();
  current.resolve(overview);
  await flush();
  expect(root.querySelector("#workspace-devices")).toBeNull();
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("lets a paused device revoke prior clipboard consent without uploading", async () => {
  mocks.workspaceUpdate.mockResolvedValue(account);
  await mount({ ...account, scopes: [...account.scopes, "clipboard"] });
  root.querySelector<HTMLButtonElement>("#workspace-clipboard")!.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenCalledExactlyOnceWith("member", {
    scope: { area: "clipboard", enabled: false },
  });
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
  expect(root.querySelector("#workspace-clipboard")?.getAttribute("aria-checked")).toBe("false");
});

it.each(["preferences", "installations", "options", "entries"] as const)(
  "can opt out of %s before the first transfer",
  async (area) => {
    mocks.workspaceUpdate.mockResolvedValue({
      ...account,
      scopes: account.scopes.filter((s) => s !== area),
    });
    await mount(account);
    const toggle = root.querySelector<HTMLButtonElement>(`#workspace-${area}`)!;
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    toggle.click();
    await flush();
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(mocks.workspaceUpdate).toHaveBeenCalledExactlyOnceWith("member", {
      scope: { area, enabled: false },
    });
    expect(mocks.workspaceRun).not.toHaveBeenCalled();
  },
);

it("does not start a transfer when the device is enabled with no scope selected", async () => {
  const empty = { ...account, scopes: [] };
  mocks.workspaceUpdate.mockResolvedValue({ ...empty, enabled: true });
  await mount(empty);
  root.querySelector<HTMLButtonElement>("#workspace-auto")!.click();
  await flush();
  expect(root.querySelector('[role="status"]')?.textContent).toMatch(/未选择同步项|No sync items/);
  const run = [...root.querySelectorAll("button")].find((button) =>
    /立即同步|Sync now/.test(button.textContent!),
  );
  expect(run?.disabled).toBe(true);
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
});

it("resolves a single conflict with the observed cloud revision and device stamp", async () => {
  const issue: WorkspaceIssue = {
    scope: "global",
    area: "preferences",
    key: ["theme"],
    revision: 18,
    deviceStamp: "observed",
    kind: "conflict",
    deviceSummary: "dark",
    cloudSummary: "light",
    hasPackage: false,
  };
  mocks.workspaceRun.mockResolvedValue({ ...account, enabled: true });
  await mount({ ...account, enabled: true, issues: [issue], issueCount: 1 });
  expect(root.querySelector("article h4")?.textContent).toMatch(/主题|Theme/);
  expect(root.querySelector("article h4")?.textContent).not.toContain("theme");
  const buttons = root.querySelectorAll<HTMLButtonElement>("article button");
  expect(buttons).toHaveLength(2);
  buttons[1]?.click();
  await flush();
  expect(mocks.workspaceRun).toHaveBeenCalledExactlyOnceWith({
    scope: "global",
    area: "preferences",
    key: ["theme"],
    revision: 18,
    deviceStamp: "observed",
    choice: "cloud",
  });
});

it("displays localized setting labels instead of raw preference keys in conflicts", async () => {
  const issue: WorkspaceIssue = {
    scope: "device:desk",
    area: "preferences",
    key: ["windowTop"],
    revision: 26,
    deviceStamp: "local:0",
    kind: "conflict",
    deviceSummary: "120",
    cloudSummary: "119",
    hasPackage: false,
  };
  await mount({ ...account, enabled: true, issues: [issue], issueCount: 1 });
  const heading = root.querySelector("article h4")?.textContent ?? "";
  expect(heading).toMatch(/顶部距离|Default window top offset/);
  expect(heading).not.toContain("windowTop");
});

it("lists unfinished sync areas as pending work that can be retried", async () => {
  const unfinished: WorkspaceStatus = {
    ...account,
    enabled: true,
    pending: true,
    pendingAreas: ["clipboard"],
  };
  mocks.workspaceRun.mockResolvedValue({ ...unfinished, pending: false, pendingAreas: [] });
  await mount(unfinished);
  const card = root.querySelector('[aria-label^="待处理"]')!;
  expect(card.textContent).toMatch(/待处理（1）/);
  expect(card.textContent).toContain("剪贴板历史");
  expect(card.textContent).not.toMatch(/还有变更待处理/);
  card.querySelector<HTMLButtonElement>("article button")!.click();
  await flush();
  expect(mocks.workspaceRun).toHaveBeenCalledOnce();
});

it("offers plugin management for review_plugin issues and prepares cloud packages when available", async () => {
  const issue: WorkspaceIssue = {
    scope: "global",
    area: "installations",
    key: ["example"],
    revision: 1,
    deviceStamp: "installed",
    kind: "review_plugin",
    deviceSummary: "1.0.0",
    cloudSummary: "",
    hasPackage: false,
  };
  await mount({ ...account, enabled: true, issues: [issue], issueCount: 1 });
  const button = root.querySelector<HTMLButtonElement>("article button");
  expect(button?.textContent).toMatch(/打开插件管理|Open Plugins/);

  app?.unmount();
  app = undefined;

  const draft = { token: "tok-1" };
  mocks.workspacePreparePlugin.mockResolvedValue(draft);
  const prepared = vi.fn();
  app = createApp(() =>
    h(TooltipProvider, null, () =>
      h(WorkspaceSettings, {
        status: {
          ...account,
          enabled: true,
          issues: [{ ...issue, hasPackage: true }],
          issueCount: 1,
        },
        onPrepared: prepared,
      }),
    ),
  );
  app.mount(root);
  await flush();
  const restoreBtn = root.querySelector<HTMLButtonElement>("article button")!;
  expect(restoreBtn.textContent).toMatch(/从云端恢复|Restore from cloud/);
  restoreBtn.click();
  await flush();
  expect(mocks.workspacePreparePlugin).toHaveBeenCalledExactlyOnceWith("example", 1);
  expect(prepared).toHaveBeenCalledExactlyOnceWith(draft);
});

it("supports importing config from and removing other devices", async () => {
  mocks.workspaceOverview.mockResolvedValue({
    ...overview,
    devices: [
      ...overview.devices,
      {
        id: "old-pc",
        name: "Old Workstation",
        platform: "Windows",
        version: "0.1.0",
        current: false,
        lastSeenAt: Date.UTC(2026, 10, 20),
      },
    ],
  });
  mocks.workspaceAdoptDevice.mockResolvedValue({ ok: true, seq: 12, copiedCount: 4 });
  mocks.workspaceRemoveDevice.mockResolvedValue(undefined);

  await mount(account);
  const adoptBtn = [...root.querySelectorAll("button")].find((b) =>
    /导入配置|Import config/.test(b.textContent!),
  )!;
  adoptBtn.click();
  await flush();
  expect(mocks.workspaceAdoptDevice).toHaveBeenCalledExactlyOnceWith("old-pc", false);

  const removeBtn = root.querySelector<HTMLButtonElement>(
    'button[aria-label="移除"], button[aria-label="Remove"]',
  )!;
  removeBtn.click();
  await flush();
  expect(mocks.workspaceRemoveDevice).toHaveBeenCalledExactlyOnceWith("old-pc");
});

it("hydrates cached usage and devices immediately on remount while refreshing in the background", async () => {
  await mount(account);
  expect(root.querySelector(".quota-used")?.textContent).toContain("1 MiB");
  expect(root.textContent).toContain("Sol Desk");

  app?.unmount();
  app = undefined;

  const pendingUsage = Promise.withResolvers<Pick<WorkspaceOverview, "usage">>();
  const pendingDevices = Promise.withResolvers<Pick<WorkspaceOverview, "devices">>();
  mocks.workspaceOverview
    .mockReturnValueOnce(pendingUsage.promise)
    .mockReturnValueOnce(pendingDevices.promise);

  await mount(account);
  expect(root.querySelector(".quota-used")?.textContent).toContain("1 MiB");
  expect(root.textContent).toContain("Sol Desk");

  pendingUsage.resolve({
    usage: {
      ...overview.usage,
      imageBytes: 2 * 1024 * 1024,
    },
  });
  pendingDevices.resolve({
    devices: [
      ...overview.devices,
      {
        id: "laptop",
        name: "MacBook Pro",
        platform: "macOS",
        version: "1.2.4",
        current: false,
        lastSeenAt: Date.UTC(2026, 10, 29),
      },
    ],
  });
  await flush();
  expect(root.querySelector(".quota-used")?.textContent).toContain("2 MiB");
  expect(root.textContent).toContain("MacBook Pro");
});

it("clears cached overview on sign-out", async () => {
  mocks.workspaceSignOut.mockResolvedValue(undefined);
  await mount(account);
  expect(localStorage.getItem("sol.workspace.overview.v3.usage:member")).not.toBeNull();
  expect(localStorage.getItem("sol.workspace.overview.v3.devices:member")).not.toBeNull();

  [...root.querySelectorAll("button")]
    .find((b) => /退出登录|Sign out/.test(b.textContent!))!
    .click();
  await flush();
  expect(localStorage.getItem("sol.workspace.overview.v3.usage:member")).toBeNull();
  expect(localStorage.getItem("sol.workspace.overview.v3.devices:member")).toBeNull();
});

it("shows error toast instead of sync complete when workspaceRun returns status.error", async () => {
  mocks.workspaceRun.mockResolvedValue({
    ...account,
    enabled: true,
    error: { code: "SYNC_FAILED", message: "网络超时" },
  });
  await mount({ ...account, enabled: true });
  mocks.showToast.mockClear();

  [...root.querySelectorAll("button")]
    .find((b) => /立即同步|Sync now/.test(b.textContent!))!
    .click();
  await flush();

  expect(mocks.showToast).toHaveBeenCalledExactlyOnceWith("网络超时", "error");
});
