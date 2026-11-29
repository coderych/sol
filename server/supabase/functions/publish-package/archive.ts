import { Reader, TextWriter, ZipReader } from "npm:@zip.js/zip.js@2.25.0";
import { createHash } from "node:crypto";

export const LIMIT = 128 * 1024 * 1024;

export async function hashStream(stream: ReadableStream<Uint8Array>) {
  const hash = createHash("sha256");
  let size = 0;
  for await (const bytes of stream) {
    size += bytes.length;
    if (size > LIMIT) throw new Error("Archive too large");
    hash.update(bytes);
  }
  return { hash: hash.digest("hex"), size };
}

// Fetch only directory records and the manifest; never expand the entire user-supplied ZIP in RAM.
export async function checkArchive(
  size: number,
  range: (start: number, length: number) => Promise<Uint8Array>,
  plugin: string,
  version: string,
) {
  if (!Number.isSafeInteger(size) || size < 1 || size > LIMIT)
    throw new Error("Invalid archive size");
  class ArchiveReader extends Reader<void> {
    override size = size;
    override async readUint8Array(start: number, length: number) {
      if (start < 0 || length < 0 || start + length > size || length > 8 * 1024 * 1024)
        throw new Error("Invalid ZIP directory");
      return length ? await range(start, length) : new Uint8Array();
    }
  }
  const zip = new ZipReader(new ArchiveReader(), { useWebWorkers: false, checkSignature: true });
  let manifest = false;
  let total = 0;
  const names = new Set<string>();
  try {
    for await (const entry of zip.getEntriesGenerator()) {
      const name = entry.filename.replace(/\/$/, "");
      total += entry.uncompressedSize;
      if (
        names.size >= 5000 ||
        total > LIMIT ||
        names.has(name.toLowerCase()) ||
        entry.encrypted ||
        (entry.unixMode && (entry.unixMode & 0o170000) === 0o120000) ||
        /[\\:\p{Cc}]/u.test(name) ||
        name.split("/").some((part) => !part || part === "." || part === "..") ||
        !(name === "sol.plugin.json" || /^(dist|assets)(\/|$)/.test(name))
      )
        throw new Error("Invalid ZIP entry");
      names.add(name.toLowerCase());
      if (name === "sol.plugin.json") {
        if (entry.directory || entry.uncompressedSize > 1024 * 1024)
          throw new Error("Invalid manifest");
        const value = JSON.parse(await entry.getData(new TextWriter()));
        if (value.id !== plugin || value.version !== version)
          throw new Error("Wrong package identity");
        manifest = true;
      }
    }
    if (!manifest) throw new Error("Missing manifest");
  } finally {
    await zip.close();
  }
}
