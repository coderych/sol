import { checkArchive, hashStream } from "./archive.ts";
import { Buffer } from "node:buffer";

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const reject = (status: number) =>
  Response.json({ error: "Package publication failed" }, { status });

Deno.serve(async (request) => {
  if (request.method !== "POST") return reject(405);
  const auth = request.headers.get("authorization");
  if (!auth?.startsWith("Bearer ")) return reject(401);
  const origin = Deno.env.get("SUPABASE_URL")!;
  const secret =
    JSON.parse(Deno.env.get("SUPABASE_SECRET_KEYS") || "{}").default ||
    Deno.env.get("SUPABASE_SERVICE_ROLE_KEY");
  const key =
    JSON.parse(Deno.env.get("SUPABASE_PUBLISHABLE_KEYS") || "{}").default ||
    Deno.env.get("SUPABASE_ANON_KEY");
  if (!secret || !key) return reject(503);
  const user = await fetch(`${origin}/auth/v1/user`, {
    headers: { apikey: key, Authorization: auth },
    redirect: "error",
  });
  if (!user.ok) return reject(401);
  const { id, is_anonymous } = await user.json();
  if (typeof id !== "string" || !uuid.test(id) || is_anonymous !== false) return reject(403);
  // The endpoint accepts metadata, not arbitrary URLs, storage keys, package IDs or another user's identity.
  if (!request.body) return reject(400);
  let json = "";
  for await (const chunk of request.body.pipeThrough(new TextDecoderStream())) {
    if (json.length + chunk.length > 2048) return reject(413);
    json += chunk;
  }
  let input;
  try {
    input = JSON.parse(json);
  } catch {
    return reject(400);
  }
  if (
    !input ||
    typeof input.upload !== "string" ||
    !uuid.test(input.upload) ||
    typeof input.plugin !== "string" ||
    !/^[a-z0-9][a-z0-9._-]{0,127}$/.test(input.plugin) ||
    typeof input.version !== "string" ||
    !/^[0-9][0-9A-Za-z.+-]{0,127}$/.test(input.version) ||
    typeof input.sha256 !== "string" ||
    !/^[a-f0-9]{64}$/.test(input.sha256) ||
    typeof input.enabled !== "boolean" ||
    !Number.isSafeInteger(input.expected) ||
    input.expected < 0
  )
    return reject(400);
  const admin = (path: string, init: RequestInit = {}) =>
    fetch(origin + path, {
      ...init,
      redirect: "error",
      headers: {
        apikey: secret,
        ...(secret.startsWith("sb_secret_") ? {} : { Authorization: `Bearer ${secret}` }),
        ...init.headers,
      },
    });
  const post = (path: string, data: unknown) =>
    admin(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(data),
    });
  const object = "/storage/v1/object";
  const claimed = `verify/${crypto.randomUUID()}.zip`;
  const location = `${object}/authenticated/plugin-uploads/${claimed}`;
  // Only the service can access this new name. A parallel retry cannot swap bytes between inspection and copy.
  const moved = await post(`${object}/move`, {
    bucketId: "plugin-uploads",
    sourceKey: `${id}/${input.upload}.zip`,
    destinationKey: claimed,
  });
  if (!moved.ok) return reject(409);
  try {
    const source = await admin(location);
    if (!source.ok || !source.body) return reject(502);
    if (
      source.headers.get("content-encoding") &&
      source.headers.get("content-encoding") !== "identity"
    )
      return reject(422);
    const { hash, size } = await hashStream(source.body);
    if (!size || hash !== input.sha256) return reject(422);
    const range = async (path: string, start: number, length: number) => {
      const res = await admin(path, { headers: { Range: `bytes=${start}-${start + length - 1}` } });
      if (
        res.status === 206
          ? res.headers.get("content-range") !== `bytes ${start}-${start + length - 1}/${size}`
          : !(res.status === 200 && !start && length === size)
      )
        throw new Error("Range not available");
      const bytes = new Uint8Array(await res.arrayBuffer());
      if (bytes.length !== length) throw new Error("Incomplete range");
      return bytes;
    };
    await checkArchive(
      size,
      (start, length) => range(location, start, length),
      input.plugin,
      input.version,
    );
    const dest = `${hash}.zip`;
    const copy = await post(`${object}/copy`, {
      bucketId: "plugin-uploads",
      sourceKey: claimed,
      destinationBucket: "plugin-packages",
      destinationKey: dest,
      copyMetadata: false,
      metadata: { mimetype: "application/zip", cacheControl: "private, no-store" },
    });
    if (!copy.ok) {
      const error = await copy.json().catch(() => ({}));
      if (
        copy.status !== 409 &&
        !["Duplicate", "KeyAlreadyExists", "ResourceAlreadyExists"].includes(
          error.code ?? error.error,
        )
      )
        return reject(502);
      const existing = `${object}/authenticated/plugin-packages/${dest}`;
      const info = await admin(existing, { method: "HEAD" });
      if (!info.ok || Number(info.headers.get("content-length")) !== size) return reject(409);
      for (let start = 0; start < size; start += 4 * 1024 * 1024) {
        const length = Math.min(4 * 1024 * 1024, size - start);
        const [left, right] = await Promise.all([
          range(location, start, length),
          range(existing, start, length),
        ]);
        if (Buffer.compare(left, right) !== 0) return reject(409);
      }
    }
    const receipt = await post("/rest/v1/rpc/workspace_publish_package", {
      p_user: id,
      p_plugin: input.plugin,
      p_version: input.version,
      p_hash: hash,
      p_size: size,
      p_enabled: input.enabled,
      p_expected: input.expected,
    });
    if (!receipt.ok) return reject(502);
    const result = await receipt.json();
    return result?.revision === null ||
      (Number.isSafeInteger(result?.revision) && result.revision > 0)
      ? Response.json({ revision: result.revision })
      : reject(502);
  } catch {
    return reject(422);
  } finally {
    await admin(`${object}/plugin-uploads`, {
      method: "DELETE",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ prefixes: [claimed] }),
    }).catch(() => {});
  }
});
