import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  TextReader,
  Uint8ArrayReader,
  Uint8ArrayWriter,
  ZipWriter,
} from "npm:@zip.js/zip.js@2.25.0";
import { checkArchive, hashStream, LIMIT } from "./archive.ts";

async function archive(names: string[] = [], manifest = '{"id":"example","version":"1.0.0"}') {
  const zip = new ZipWriter(new Uint8ArrayWriter(), { useWebWorkers: false, level: 0 });
  if (manifest) await zip.add("sol.plugin.json", new TextReader(manifest));
  for (const name of names) await zip.add(name, new Uint8ArrayReader(new Uint8Array(320_000)));
  return await zip.close();
}

const verify = (bytes: Uint8Array, plugin = "example") =>
  checkArchive(
    bytes.length,
    (start, length) => {
      assert.ok(start >= 0 && length > 0 && start + length <= bytes.length);
      return Promise.resolve(bytes.slice(start, start + length));
    },
    plugin,
    "1.0.0",
  );

Deno.test("hashes the original ZIP and reads only directory records and the manifest", async () => {
  const bytes = await archive(["dist/main.js"]);
  const digest = await hashStream(new Response(bytes).body!);
  assert.deepEqual(digest, {
    size: bytes.length,
    hash: createHash("sha256").update(bytes).digest("hex"),
  });
  let fetched = 0;
  await checkArchive(
    bytes.length,
    (start, length) => {
      fetched += length;
      return Promise.resolve(bytes.slice(start, start + length));
    },
    "example",
    "1.0.0",
  );
  assert.ok(fetched < bytes.length);
});

Deno.test("rejects missing, oversized and mismatched manifests", async () => {
  await assert.rejects(verify(await archive([], "")));
  await assert.rejects(verify(await archive(), "other"));
  await assert.rejects(verify(await archive([], '{"id":"example","version":"2"}')));
  await assert.rejects(verify(await archive([], " ".repeat(1024 * 1024 + 1))));
});

Deno.test("rejects non-release and case-ambiguous entries", async () => {
  await assert.rejects(verify(await archive(["settings.json"])));
  await assert.rejects(verify(await archive(["dist/App.js", "dist/app.js"])));
});

Deno.test("rejects an oversized object before requesting any ranges", async () => {
  let reads = 0;
  await assert.rejects(
    checkArchive(
      LIMIT + 1,
      () => {
        reads++;
        return Promise.resolve(new Uint8Array());
      },
      "example",
      "1.0.0",
    ),
  );
  assert.equal(reads, 0);
});
