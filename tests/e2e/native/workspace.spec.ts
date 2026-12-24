import { createHash, randomUUID } from "node:crypto";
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

interface MockUser {
  id: string;
  email: string;
  login: string;
}

const owner: MockUser = {
  id: "00000000-0000-4000-8000-000000000001",
  email: "owner@example.test",
  login: "owner",
};
const guest: MockUser = {
  id: "00000000-0000-4000-8000-000000000002",
  email: "guest@example.test",
  login: "guest",
};
const plugin = "com.sol.sdk-demo";

let activeLoginUser: MockUser = owner;
const pendingCodes = new Map<string, { user: MockUser; codeChallenge: string }>();
const pulls: { account: string; since: number; deviceId: string; areas: string[] }[] = [];
const pushes: { account: string; scope: string; area: string; key: string; value: unknown }[] = [];
const overviews: { account: string; deviceId: string }[] = [];
const requests: string[] = [];

function sha256Base64Url(input: string): string {
  return createHash("sha256").update(input).digest("base64url");
}

test.use({
  // eslint-disable-next-line no-empty-pattern -- Playwright requires destructuring fixture parameters.
  workspaceOrigin: async ({}, use) => {
    let seq = 0;
    await using server = createServer(async (req, res) => {
      const url = new URL(req.url!, "http://127.0.0.1");
      requests.push(`${url.pathname}${url.search}`);
      const reply = (value: unknown) =>
        res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(value));

      if (url.pathname === "/auth/v1/authorize") {
        const provider = url.searchParams.get("provider");
        const redirectTo = url.searchParams.get("redirect_to");
        const codeChallenge = url.searchParams.get("code_challenge");
        const method = url.searchParams.get("code_challenge_method");
        if (provider !== "github" || method !== "s256" || !redirectTo || !codeChallenge) {
          return res.writeHead(400).end("invalid oauth authorize params");
        }
        const target = new URL(redirectTo);
        if (!target.searchParams.get("state")) return res.writeHead(400).end("missing OAuth state");
        const code = `pkce-${randomUUID()}`;
        pendingCodes.set(code, { user: activeLoginUser, codeChallenge });
        target.searchParams.set("code", code);
        return res.writeHead(302, { Location: target.toString() }).end();
      }

      if (url.pathname === "/auth/v1/token" && url.searchParams.get("grant_type") === "pkce") {
        const { auth_code, code_verifier } = (await json(req)) as {
          auth_code: string;
          code_verifier: string;
        };
        const pending = pendingCodes.get(auth_code);
        pendingCodes.delete(auth_code);
        if (!pending) return res.writeHead(400).end("unknown auth_code");
        if (sha256Base64Url(code_verifier) !== pending.codeChallenge) {
          return res.writeHead(400).end("pkce verifier mismatch");
        }
        const { user } = pending;
        return reply({
          access_token: `test-${user.id}`,
          refresh_token: `refresh-${user.id}`,
          expires_in: 3600,
          user: {
            id: user.id,
            email: user.email,
            user_metadata: { user_name: user.login },
          },
        });
      }

      if (url.pathname === "/auth/v1/logout") return res.writeHead(204).end();

      const user = [owner, guest].find(
        (member) => req.headers.authorization === `Bearer test-${member.id}`,
      );
      if (!user) return res.writeHead(401).end();

      if (url.pathname === "/rest/v1/rpc/sync_overview") {
        const { p_device_id, p_device_name, p_platform, p_version } = (await json(req)) as {
          p_device_id: string;
          p_device_name: string;
          p_platform: string;
          p_version: string;
        };
        overviews.push({ account: user.id, deviceId: p_device_id });
        return reply({
          devices: [
            {
              id: p_device_id,
              name: p_device_name,
              platform: p_platform,
              version: p_version,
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
            imageLimit: 1048576,
            packageLimit: 134217728,
            recordCount: 0,
            deviceRecordCount: 0,
          },
        });
      }

      if (url.pathname === "/rest/v1/rpc/sync_pull") {
        const { p_since, p_device_id, p_areas } = (await json(req)) as {
          p_since: number;
          p_device_id: string;
          p_areas: string[];
        };
        pulls.push({ account: user.id, since: p_since, deviceId: p_device_id, areas: p_areas });
        if (user.id === guest.id && p_areas.includes("entries") && p_since === 0) {
          const recordSeq = Math.max(++seq, 1);
          return reply({
            seq: recordSeq,
            minSeq: 0,
            fullResyncRequired: false,
            records: [
              {
                scope: "global",
                area: "entries",
                key: `kv/${plugin}/from-cloud`,
                seq: recordSeq,
                deleted: false,
                value: "Guest",
                clientUpdatedAt: Date.now(),
              },
            ],
          });
        }
        return reply({ seq, minSeq: 0, fullResyncRequired: false, records: [] });
      }

      if (url.pathname === "/rest/v1/rpc/sync_push") {
        const { p_changes } = (await json(req)) as {
          p_changes: { scope: string; area: string; key: string; value: unknown }[];
        };
        const applied = p_changes.map((change) => {
          pushes.push({
            account: user.id,
            scope: change.scope,
            area: change.area,
            key: change.key,
            value: change.value,
          });
          return { scope: change.scope, area: change.area, key: change.key, seq: ++seq };
        });
        return reply({ seq, applied, conflicts: [], superseded: [] });
      }

      if (url.pathname === "/rest/v1/rpc/sync_check_packages") {
        const { p_hashes } = (await json(req)) as { p_hashes: string[] };
        return reply({ missing: p_hashes ?? [] });
      }

      if (url.pathname === "/rest/v1/rpc/sync_register_package") {
        return reply({ ok: true, deduplicated: false, byteSize: 0 });
      }

      if (url.pathname === "/rest/v1/rpc/sync_check_clipboard_blobs") {
        const { p_hashes } = (await json(req)) as { p_hashes: string[] };
        return reply({ missing: p_hashes ?? [] });
      }

      if (url.pathname === "/rest/v1/rpc/sync_register_clipboard_blob") {
        return reply({ ok: true, byteSize: 0 });
      }

      if (url.pathname === "/rest/v1/rpc/sync_evict_clipboard_for_quota") {
        return reply({ ok: true, evictedKeys: [], evictedBlobs: [], freedBytes: 0 });
      }

      if (url.pathname === "/rest/v1/rpc/sync_adopt_device") {
        return reply({ ok: true, seq, copiedCount: 0 });
      }

      if (url.pathname === "/rest/v1/rpc/sync_remove_device") {
        return reply({ ok: true });
      }

      return res.writeHead(404).end();
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("未启动测试同步服务");
    await use(`http://127.0.0.1:${address.port}`);
  },
});

test("同一设备 GitHub OAuth 换号后使用当前账号同步，重启和切回保留本机各自开关", async ({
  native,
}) => {
  let page = native.page;

  const signIn = async (user: MockUser): Promise<WorkspaceStatus | null> => {
    activeLoginUser = user;
    return invoke<WorkspaceStatus | null>(page, "workspace_authenticate", {
      request: { method: "github", attempt: randomUUID() },
    });
  };
  const signOut = () => invoke(page, "workspace_sign_out");
  const overview = (accountId: string) =>
    invoke<WorkspaceOverview>(page, "workspace_overview", {
      accountId,
      section: "devices",
    });
  const scope = (accountId: string, area: WorkspaceArea, enabled: boolean) =>
    invoke(page, "workspace_update", { accountId, change: { scope: { area, enabled } } });
  const defaults: WorkspaceArea[] = ["preferences", "installations", "options", "entries"];
  const db = new DatabaseSync(join(native.root, "sol.db"));

  try {
    db.prepare(
      "INSERT INTO plugin_storage(plugin_id,key,scope,value_json,updated_at) VALUES(?,?,?,?,?)",
    ).run(plugin, "from-device", "global", JSON.stringify("Local"), Date.now());

    const ownerStatus = await signIn(owner);
    expect(ownerStatus).toMatchObject({
      account: { id: owner.id, email: owner.email },
      enabled: false,
      auto: false,
      scopes: defaults,
    });

    const ownerOverview = await overview(owner.id);
    const desk = ownerOverview.devices[0]!;
    expect(desk).toMatchObject({
      id: expect.stringMatching(/^.+$/),
      current: true,
    });
    expect(desk.name.length).toBeGreaterThan(0);
    expect(ownerOverview.usage).toMatchObject({
      payloadBytes: 0,
      recordCount: 0,
      clipboardItems: 0,
      deviceRecordCount: 0,
    });
    expect(pulls).toHaveLength(0);

    await scope(owner.id, "installations", false);
    expect(await invoke(page, "workspace_run")).toMatchObject({ enabled: false, error: null });
    expect(pulls.at(-1)).toMatchObject({
      account: owner.id,
      deviceId: desk.id,
      areas: ["preferences", "options", "entries"],
    });
    expect(pushes).toContainEqual({
      account: owner.id,
      scope: "global",
      area: "entries",
      key: `kv/${plugin}/from-device`,
      value: "Local",
    });

    await scope(owner.id, "clipboard", true);
    await invoke(page, "workspace_update", {
      accountId: owner.id,
      change: { enabled: true, auto: true },
    });

    await signOut();
    pulls.length = 0;

    const guestStatus = await signIn(guest);
    expect(guestStatus).toMatchObject({
      account: { id: guest.id, email: guest.email },
      enabled: false,
      scopes: defaults,
      lastSyncAt: null,
    });
    expect(pulls).toHaveLength(0);

    for (const area of defaults) await scope(guest.id, area, false);
    await invoke(page, "workspace_update", { accountId: guest.id, change: { enabled: true } });
    const beforeRun = requests.length;
    expect(await invoke(page, "workspace_run")).toMatchObject({ lastSyncAt: null });
    expect(requests).toHaveLength(beforeRun);

    await scope(guest.id, "entries", true);
    expect(await invoke(page, "workspace_run")).toMatchObject({
      account: { id: guest.id, email: guest.email },
      scopes: ["entries"],
      error: null,
    });
    expect(
      db
        .prepare("SELECT value_json FROM plugin_storage WHERE plugin_id=? AND key='from-cloud'")
        .get(plugin),
    ).toMatchObject({ value_json: JSON.stringify("Guest") });
    expect(pushes).toContainEqual({
      account: guest.id,
      scope: "global",
      area: "entries",
      key: `kv/${plugin}/from-device`,
      value: "Local",
    });

    pulls.length = 0;
    page = await native.restart();
    expect(await invoke(page, "workspace_status")).toMatchObject({
      account: { id: guest.id, email: guest.email },
      scopes: ["entries"],
      enabled: true,
      auto: false,
      error: null,
    });
    expect(pulls).toHaveLength(0);
    await invoke(page, "workspace_run");
    expect(pulls).toContainEqual(
      expect.objectContaining({ account: guest.id, areas: ["entries"] }),
    );

    await signOut();
    expect(await signIn(owner)).toMatchObject({
      account: { id: owner.id, email: owner.email },
      scopes: ["preferences", "options", "entries", "clipboard"],
      enabled: true,
      auto: true,
    });
    expect((await overview(owner.id)).devices[0]!.id).toBe(desk.id);
    expect(overviews.some((entry) => entry.account === owner.id)).toBe(true);
  } finally {
    db.close();
    await signOut().catch(() => undefined);
  }
});
