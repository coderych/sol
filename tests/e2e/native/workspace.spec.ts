import { once } from "node:events";
import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { json } from "node:stream/consumers";
import type {
  WorkspaceArea,
  WorkspaceOverview,
  WorkspaceStatus,
} from "../../../apps/desktop/src/lib/workspace";
import { expect, invoke, test } from "../support/native-host";

const owner = { id: "00000000-0000-4000-8000-000000000001", email: "owner@example.test" };
const guest = { id: "00000000-0000-4000-8000-000000000002", email: "guest@example.test" };
const tokenPath = "/auth/v1/token?grant_type=password";
const pages: { account: string; area: string }[] = [];
const writes: { account: string; area: string; body: unknown }[] = [];
const requests: string[] = [];
const reports: { account: string; device: string; details: boolean }[] = [];
const plugin = "com.sol.sdk-demo";

test.use({
  // eslint-disable-next-line no-empty-pattern -- Playwright requires destructuring fixture parameters.
  workspaceOrigin: async ({}, use) => {
    let revision = 0;
    await using server = createServer(async (req, res) => {
      requests.push(req.url!);
      const reply = (value: unknown) =>
        res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(value));
      if (req.url === "/auth/v1/logout?scope=local") return res.writeHead(204).end();
      if (req.url === tokenPath) {
        const { email } = (await json(req)) as { email: string };
        const user = [owner, guest].find((member) => member.email === email);
        if (!user) return res.writeHead(400).end();
        return reply({
          user,
          access_token: `test-${user.id}`,
          refresh_token: "test",
          expires_in: 3600,
        });
      }
      if (req.url === "/auth/v1/signup") return reply({}); // Await email confirmation.
      const user = [owner, guest].find(
        (member) => req.headers.authorization === `Bearer test-${member.id}`,
      );
      if (!user) return res.writeHead(401).end();
      if (req.url === "/rest/v1/rpc/workspace_overview") {
        const { p_id, p_name, p_platform, p_version, p_details, p_section } = (await json(req)) as {
          p_id: string;
          p_name: string;
          p_platform: string;
          p_version: string;
          p_details: boolean;
          p_section: keyof WorkspaceOverview | null;
        };
        reports.push({ account: user.id, device: p_id, details: p_details });
        const overview = {
          devices: [
            {
              id: p_id,
              name: p_name,
              platform: p_platform,
              version: p_version,
              current: true,
              lastSeenAt: Date.now(),
            },
          ],
          usage: {
            payloadBytes: 0,
            imageBytes: 0,
            fileBytes: 0,
            attachmentQuota: 1073741824,
            packageBytes: 0,
            clipboardItems: 0,
            imageLimit: 10485760,
            packageLimit: 134217728,
          },
        };
        return reply(p_details && p_section ? { [p_section]: overview[p_section] } : null);
      }
      if (req.url === "/rest/v1/rpc/workspace_page") {
        const { p_area, p_after } = (await json(req)) as { p_area: string; p_after: number };
        pages.push({ account: user.id, area: p_area });
        if (user.id === guest.id && p_area === "entries" && p_after === 0) {
          return reply([{ key: [plugin, "from-cloud"], revision: 1, body: { value: "Guest" } }]);
        }
        return reply([]);
      }
      if (req.url === "/rest/v1/rpc/workspace_commit") {
        const { p_area, p_edits } = (await json(req)) as {
          p_area: string;
          p_edits: { body: unknown }[];
        };
        for (const edit of p_edits)
          writes.push({ account: user.id, area: p_area, body: edit.body });
        return reply(p_edits.map(() => ++revision));
      }
      return res.writeHead(404).end();
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("未启动测试认证服务");
    await use(`http://127.0.0.1:${address.port}`);
  },
});

test("同一设备换号后使用当前账号同步，重启和切回都保留各自的设置", async ({ native }) => {
  let page = native.page;
  const signIn = (email: string, register = false) =>
    invoke<WorkspaceStatus | null>(page, "workspace_authenticate", {
      request: { method: "email", email, password: "fixture", register },
    });
  const signOut = () => invoke(page, "workspace_sign_out");
  const overview = (accountId: string) =>
    invoke<Pick<WorkspaceOverview, "devices">>(page, "workspace_overview", {
      accountId,
      section: "devices",
    });
  const scope = (accountId: string, area: WorkspaceArea, enabled: boolean) =>
    invoke(page, "workspace_update", { accountId, change: { scope: { area, enabled } } });
  const defaults = ["preferences", "installations", "options", "entries"];
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.prepare("INSERT INTO plugin_storage VALUES(?,?,?)").run(
      plugin,
      "from-device",
      JSON.stringify("Local"),
    );
    await signIn(owner.email);
    const desk = (await overview(owner.id)).devices[0]!;
    expect(desk).toMatchObject({
      id: expect.stringMatching(/^[\da-f-]{36}$/),
      name: expect.anything(),
      platform: "Windows",
      current: true,
    });
    expect(desk.name.length).toBeGreaterThan(0);
    expect(pages).toHaveLength(0);
    const usage = await invoke(page, "workspace_overview", {
      accountId: owner.id,
      section: "usage",
    });
    expect(usage).toMatchObject({ usage: { attachmentQuota: 1073741824 } });
    expect(usage).not.toHaveProperty("devices");
    await scope(owner.id, "installations", false);
    // A deliberate first manual transfer must not opt the account into automatic transfers.
    expect(await invoke(page, "workspace_run")).toMatchObject({ enabled: false, error: null });
    expect(pages.map((p) => p.area)).toEqual(["preferences", "options", "entries"]);
    await expect
      .poll(() => reports)
      .toContainEqual({ account: owner.id, device: desk.id, details: false });
    await scope(owner.id, "clipboard", true);
    await invoke(page, "workspace_update", {
      accountId: owner.id,
      change: { enabled: true, auto: true },
    });
    await signOut();
    pages.length = 0;

    const status = await signIn(guest.email);
    expect(status).toMatchObject({
      account: guest,
      enabled: false,
      scopes: defaults,
      lastSyncAt: null,
    });
    expect(pages).toHaveLength(0);
    const priorReports = reports.length;
    await expect(overview(owner.id)).rejects.toMatchObject({ code: "WORKSPACE_SESSION" });
    expect(reports).toHaveLength(priorReports);
    await expect(scope(owner.id, "clipboard", true)).rejects.toMatchObject({
      code: "WORKSPACE_SESSION",
    });
    const guestDevice = (await overview(guest.id)).devices[0]!.id;
    expect(guestDevice).not.toBe(desk.id);
    for (const area of ["preferences", "installations", "options", "entries"] as const)
      await scope(guest.id, area, false);
    await invoke(page, "workspace_update", { accountId: guest.id, change: { enabled: true } });
    const beforeRun = requests.length;
    expect(await invoke(page, "workspace_run")).toMatchObject({ lastSyncAt: null });
    await expect(
      invoke(page, "workspace_run", {
        decision: {
          area: "preferences",
          key: ["theme"],
          revision: 1,
          deviceStamp: "previous",
          choice: "cloud",
        },
      }),
    ).rejects.toMatchObject({ code: "WORKSPACE_PAUSED" });
    await expect(
      invoke(page, "workspace_prepare_plugin", { id: plugin, revision: 1 }),
    ).rejects.toMatchObject({ code: "WORKSPACE_PAUSED" });
    expect(requests).toHaveLength(beforeRun);
    await scope(guest.id, "options", true);
    await scope(guest.id, "entries", true);
    await scope(guest.id, "options", false);
    // One automatic exchange, using the final selection without a manual run.
    await expect.poll(() => pages).toContainEqual({ account: guest.id, area: "entries" });
    expect(await invoke(page, "workspace_status")).toMatchObject({
      account: guest,
      scopes: ["entries"],
      error: null,
    });
    expect(
      db
        .prepare("SELECT value_json FROM plugin_storage WHERE plugin_id=? AND key='from-cloud'")
        .get(plugin),
    ).toMatchObject({ value_json: JSON.stringify("Guest") });
    expect(pages).toEqual([{ account: guest.id, area: "entries" }]);
    for (const account of [owner.id, guest.id])
      expect(writes).toContainEqual({ account, area: "entries", body: { value: "Local" } });
    expect(writes.filter((w) => w.account === guest.id).every((w) => w.area === "entries")).toBe(
      true,
    );

    pages.length = 0;
    page = await native.restart();
    // Startup sync must use the restored session, without a new sign-in or manual run.
    await expect.poll(() => pages).toContainEqual({ account: guest.id, area: "entries" });
    expect(await invoke(page, "workspace_status")).toMatchObject({
      account: guest,
      scopes: ["entries"],
      enabled: true,
      error: null,
    });
    expect(pages.every((p) => p.account === guest.id && p.area === "entries")).toBe(true);
    expect((await overview(guest.id)).devices[0]!.id).toBe(guestDevice);

    await invoke(page, "workspace_update", { accountId: guest.id, change: { auto: false } });
    pages.length = 0;
    page = await native.restart();
    expect(await invoke(page, "workspace_status")).toMatchObject({
      account: guest,
      enabled: true,
      auto: false,
      lastSyncAt: null,
    });
    expect(pages).toHaveLength(0);
    await invoke(page, "workspace_run");
    expect(pages).toEqual([{ account: guest.id, area: "entries" }]);

    await signOut();
    expect(await signIn("new@example.test", true)).toBeNull();
    expect(await signIn(owner.email)).toMatchObject({
      account: owner,
      scopes: ["preferences", "options", "entries", "clipboard"],
      enabled: true,
      auto: true,
    });
    expect((await overview(owner.id)).devices[0]!.id).toBe(desk.id);
  } finally {
    db.close();
    await signOut();
  }
});
