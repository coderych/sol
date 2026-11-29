import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createHash, randomUUID } from "node:crypto";
import process from "node:process";
import { strToU8, zipSync } from "fflate";

// This test creates accounts and data. Never run it against a hosted project.
const origin = "http://127.0.0.1:55321";
const key = process.env.SOL_WORKSPACE_PUBLIC_KEY;
assert.ok(key, "Set SOL_WORKSPACE_PUBLIC_KEY from the local `supabase status -o env`");
const keyClaims = key.startsWith("sb_publishable_")
  ? { role: "anon" }
  : JSON.parse(Buffer.from(key.split(".")[1] ?? "", "base64url").toString());
assert.equal(keyClaims.role, "anon", "Use a local public key, never a service key");

function request(route, token, { method = "GET", json, body, headers } = {}) {
  const payload = json ? JSON.stringify(json) : body;
  return fetch(`${origin}${route}`, {
    method,
    headers: {
      apikey: key,
      ...(token && { Authorization: `Bearer ${token}` }),
      ...(json && { "Content-Type": "application/json" }),
      ...headers,
    },
    ...(method !== "GET" && payload !== undefined && { body: payload }),
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
}

async function checked(response) {
  assert.ok(response.ok, `${new URL(response.url).pathname} returned ${response.status}`);
  return response;
}

async function post(route, json, token) {
  return (await checked(await request(route, token, { method: "POST", json }))).json();
}

const rpc = (token, name, json) => post(`/rest/v1/rpc/workspace_${name}`, json, token);
const page = (token, area, after = 0) => rpc(token, "page", { p_area: area, p_after: after });
const commit = async (token, area, key, expected, body) =>
  (await rpc(token, "commit", { p_area: area, p_edits: [{ key, expected, body }] }))[0];
const credentials = () => ({ email: `${randomUUID()}@example.com`, password: randomUUID() });
const account = credentials();
const device = await post("/auth/v1/signup", account);
const a = device.access_token;
const b = (await post("/auth/v1/token?grant_type=password", account)).access_token;
const otherDevice = await post("/auth/v1/signup", credentials());
const other = otherDevice.access_token;
assert.ok(a && b && other, "Expected confirmed local Auth sessions");

await commit(a, "profile", ["name"], 0, "Local member");
const themes = ["dark", "light"];
const race = await Promise.all(
  themes.map((theme, i) => commit(i === 0 ? a : b, "preferences", ["theme"], 0, theme)),
);
const winner = race.findIndex((revision) => Number.isSafeInteger(revision) && revision > 0);
assert.notEqual(winner, -1);
assert.equal(race[1 - winner], null, "One concurrent edit must be refused");
assert.equal(await commit(b, "preferences", ["theme"], 0, themes[winner]), race[winner]);
assert.deepEqual(await page(b, "preferences"), [
  { key: ["theme"], revision: race[winner], body: themes[winner] },
]);
assert.deepEqual(await page(b, "preferences", race[winner]), []);

const plugin = "org.sol.example";
const entryKey = [plugin, "item"];
const textKey = [`clipboard-${randomUUID()}`];
const areas = [
  ["options", [plugin], { schema: "f".repeat(64), values: { layout: "compact" } }],
  ["entries", entryKey, { value: null }],
  ["clipboard", textKey, { copiedAt: 42, pinned: false, text: "private text", image: null }],
];
for (const [area, recordKey, body] of areas) {
  const revision = await commit(a, area, recordKey, 0, body);
  assert.ok(revision > 0);
  assert.deepEqual(await page(b, area), [{ key: recordKey, revision, body }]);
}
const entryRevision = (await page(b, "entries"))[0].revision;
const removal = await commit(b, "entries", entryKey, entryRevision, null);
assert.deepEqual(await page(a, "entries", entryRevision), [
  { key: entryKey, revision: removal, body: null },
]);
assert.equal((await page(b, "profile"))[0].body, "Local member");
for (const area of ["profile", "preferences", ...areas.map(([area]) => area)]) {
  assert.deepEqual(await page(other, area), []);
}

const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==",
  "base64",
);
const clip = `clipboard-${randomUUID()}`;
const digest = createHash("sha256").update(png).digest("hex");
const path = `${device.user.id}/${clip}/${digest}`;
const bucket = "workspace-clipboard";
const upload = (token) =>
  request(`/storage/v1/object/${bucket}/${path}`, token, {
    method: "POST",
    headers: { "Content-Type": "image/png", "Cache-Control": "max-age=0", "x-upsert": "false" },
    body: png,
  });
const download = (token) => request(`/storage/v1/object/authenticated/${bucket}/${path}`, token);
const remove = (token) =>
  request(`/storage/v1/object/${bucket}`, token, { method: "DELETE", json: { prefixes: [path] } });
const image = {
  copiedAt: 43,
  pinned: false,
  text: null,
  image: { digest, mime: "image/png", bytes: png.length, width: 1, height: 1 },
};

assert.ok(!(await upload(other)).ok, "Another account cannot write to this path");
assert.equal(await rpc(a, "prepare_clip", { p_id: clip, p_body: image }), "ready");
await checked(await upload(a));
assert.ok(!(await upload(b)).ok, "Duplicate uploads must not overwrite bytes");
const revision = await commit(a, "clipboard", [clip], 0, image);
assert.deepEqual(await page(b, "clipboard", revision - 1), [
  { key: [clip], revision, body: image },
]);
await remove(b);
assert.deepEqual(Buffer.from(await (await checked(await download(b))).arrayBuffer()), png);
assert.ok(!(await download(other)).ok, "Another account cannot read this image");

const retired = await commit(b, "clipboard", [clip], revision, null);
assert.deepEqual(await page(a, "clipboard", revision), [
  { key: [clip], revision: retired, body: null },
]);
assert.deepEqual(await rpc(other, "retired_images", {}), []);
assert.deepEqual(await rpc(a, "retired_images", {}), [path]);
await checked(await remove(b));
assert.deepEqual(await rpc(a, "retired_images", {}), []);
assert.ok(!(await download(a)).ok, "Removed object must not download");

const fileClip = `clipboard-${randomUUID()}`;
const fileBytes = Buffer.from("ordinary clipboard file");
const fileHash = createHash("sha256").update(fileBytes).digest("hex");
const fileBody = {
  copiedAt: 44,
  pinned: true,
  text: null,
  image: null,
  files: [{ name: "notes.txt", bytes: fileBytes.length, digest: fileHash }],
};
const fileKey = `${device.user.id}/${fileClip}/file-0-${fileHash}`;
assert.equal(await rpc(a, "prepare_clip", { p_id: fileClip, p_body: fileBody }), "ready");
await checked(
  await request(`/storage/v1/object/${bucket}/${fileKey}`, a, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body: fileBytes,
  }),
);
const fileRevision = await commit(a, "clipboard", [fileClip], 0, fileBody);
assert.deepEqual(await page(b, "clipboard", fileRevision - 1), [
  { key: [fileClip], revision: fileRevision, body: fileBody },
]);
assert.deepEqual(
  Buffer.from(
    await (
      await checked(await request(`/storage/v1/object/authenticated/${bucket}/${fileKey}`, b))
    ).arrayBuffer(),
  ),
  fileBytes,
);
await commit(b, "clipboard", [fileClip], fileRevision, null);
await checked(
  await request(`/storage/v1/object/${bucket}`, a, {
    method: "DELETE",
    json: { prefixes: [fileKey] },
  }),
);
const version = "1.0.0";
const zip = zipSync({
  "sol.plugin.json": strToU8(
    JSON.stringify({
      id: plugin,
      version,
      name: "Smoke",
      description: "Sync test",
      engines: { sol: "^0.1.0" },
      icon: "assets/icon.png",
      commands: [{ code: "view", name: "View", type: "ui", entry: "dist/view.html" }],
      permissions: [],
    }),
  ),
  "assets/icon.png": png,
  "dist/view.html": strToU8("<!doctype html><title>Smoke</title>"),
});
const sha256 = createHash("sha256").update(zip).digest("hex");
const downloadZip = (token) =>
  request(`/storage/v1/object/authenticated/plugin-packages/${sha256}.zip`, token);
const attach = (token, upload, expected, overrides = {}) =>
  request("/functions/v1/publish-package", token, {
    method: "POST",
    json: { upload, plugin, version, enabled: false, expected, sha256, ...overrides },
  });
async function stage(token, owner) {
  const upload = randomUUID();
  await checked(
    await request(`/storage/v1/object/plugin-uploads/${owner}/${upload}.zip`, token, {
      method: "POST",
      headers: { "content-type": "application/zip", "x-upsert": "false" },
      body: zip,
    }),
  );
  return upload;
}
assert.deepEqual(await page(a, "installations"), []);
const uploadId = await stage(a, device.user.id);
assert.ok(!(await attach(other, uploadId, 0)).ok, "Cannot publish another account's upload");
const published = await (await checked(await attach(a, uploadId, 0))).json();
assert.ok(published.revision > 0);
assert.deepEqual((await page(b, "installations"))[0].body, {
  version,
  enabled: false,
  sha256,
});
assert.deepEqual(new Uint8Array(await (await checked(await downloadZip(b))).arrayBuffer()), zip);
assert.deepEqual(await page(other, "installations"), []);
assert.ok(!(await downloadZip(other)).ok, "Knowing the digest does not authorize download");
const mismatch = await stage(other, otherDevice.user.id);
assert.equal((await attach(other, mismatch, 0, { version: "2.0.0" })).status, 422);
assert.ok(!(await downloadZip(other)).ok, "Rejected manifests do not grant a reference");
const shared = await (
  await checked(await attach(other, await stage(other, otherDevice.user.id), 0))
).json();
assert.ok(shared.revision > 0);
const enabled = { version, sha256, enabled: true };
const toggled = await commit(b, "installations", [plugin], published.revision, enabled);
assert.ok(toggled > published.revision);
assert.deepEqual((await page(a, "installations", published.revision))[0].body, enabled);
assert.ok((await commit(b, "installations", [plugin], toggled, null)) > toggled);
assert.ok(
  !(await downloadZip(a)).ok,
  "An uninstalled archive is no longer readable by that account",
);
assert.deepEqual(
  new Uint8Array(await (await checked(await downloadZip(other))).arrayBuffer()),
  zip,
);
console.log(
  "Workspace smoke passed: Auth, six domains, concurrency, private images and shared ZIPs.",
);
