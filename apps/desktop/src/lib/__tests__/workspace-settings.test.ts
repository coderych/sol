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
  clipboardFiles: false,
  scopes: ["preferences", "installations", "options", "entries"],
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
    imageBytes: 4096,
    fileBytes: 2048,
    attachmentQuota: 1073741824,
    packageBytes: 1048576,
    clipboardItems: 3,
    imageLimit: null,
    packageLimit: 134217728,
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

it("shows auth errors inside the dialog and keeps email confirmation distinct from sign-in", async () => {
  mocks.workspaceAuthenticate
    .mockRejectedValueOnce({ message: "Denied" })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce(account);
  const dialog = await openLogin();
  dialog.querySelector<HTMLButtonElement>("button")!.click();
  await flush();
  expect(dialog.querySelector('[role="alert"]')?.textContent).toBe("Denied");
  [...dialog.querySelectorAll("button")]
    .find((button) => /创建账号|Create an account/.test(button.textContent ?? ""))!
    .click();
  await flush();
  const fill = (id: string, value: string) => {
    const input = dialog.querySelector<HTMLInputElement>(id)!;
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };
  fill("#workspace-email", "member@example.test");
  fill("#workspace-password", "test-password");
  await nextTick();
  const submit = () =>
    dialog
      .querySelector("form")!
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  submit();
  await flush();
  const credentials = { method: "email", email: "member@example.test", password: "test-password" };
  expect(mocks.workspaceAuthenticate).toHaveBeenLastCalledWith({ ...credentials, register: true });
  expect(dialog.querySelector('[role="status"]')?.textContent).toMatch(
    /确认邮件|confirmation email/,
  );
  expect(dialog.querySelector<HTMLInputElement>("#workspace-password")!.value).toBe("");
  expect(authenticated).not.toHaveBeenCalled();
  fill("#workspace-password", "test-password");
  await nextTick();
  submit();
  await flush();
  expect(mocks.workspaceAuthenticate).toHaveBeenLastCalledWith({ ...credentials, register: false });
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
  expect(root.querySelector<HTMLButtonElement>("#workspace-clipboard-files")?.disabled).toBe(true);
  expect(entries.getAttribute("aria-checked")).toBe("false");
  expect(root.textContent).not.toContain("fixture save failed");
});

it("requires separate consent for ordinary clipboard files", async () => {
  await mount({ ...account, scopes: [...account.scopes, "clipboard"] });
  const files = root.querySelector<HTMLButtonElement>("#workspace-clipboard-files")!;
  expect(files.getAttribute("aria-checked")).toBe("false");
  mocks.workspaceUpdate.mockResolvedValue({
    ...account,
    clipboardFiles: true,
    scopes: [...account.scopes, "clipboard"],
  });
  files.click();
  await flush();
  expect(mocks.workspaceUpdate).toHaveBeenCalledExactlyOnceWith("member", { clipboardFiles: true });
  expect(mocks.workspaceRun).not.toHaveBeenCalled();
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
  expect(quota.querySelector("progress")?.value).toBe(1054720);
  expect(quota.querySelector("dd")).toBeNull();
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
  const buttons = root.querySelectorAll<HTMLButtonElement>("article button");
  expect(buttons).toHaveLength(2);
  buttons[1]?.click();
  await flush();
  expect(mocks.workspaceRun).toHaveBeenCalledExactlyOnceWith({
    area: "preferences",
    key: ["theme"],
    revision: 18,
    deviceStamp: "observed",
    choice: "cloud",
  });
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

it("opens an install preview only after the user requests a cloud package", async () => {
  const issue: WorkspaceIssue = {
    area: "installations",
    key: ["org.sol.example"],
    revision: 12,
    deviceStamp: "absent",
    kind: "review_plugin",
    deviceSummary: "",
    cloudSummary: "1.0.0",
    hasPackage: true,
  };
  mocks.workspacePreparePlugin.mockResolvedValue({ token: "preview" });
  await mount({ ...account, enabled: true, issues: [issue], issueCount: 1 });
  expect(mocks.workspacePreparePlugin).not.toHaveBeenCalled();
  root.querySelector<HTMLButtonElement>("article button")?.click();
  await flush();
  expect(mocks.workspacePreparePlugin).toHaveBeenCalledExactlyOnceWith("org.sol.example", 12);
});

it("offers plugin management, not a download, when the cloud installation was deleted", async () => {
  const issue: WorkspaceIssue = {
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
  button?.click();
  expect(mocks.workspacePreparePlugin).not.toHaveBeenCalled();
});
