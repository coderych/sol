export type FileKind = "text" | "image" | "svg" | "pdf" | "audio" | "video" | "binary";

const IMAGE_EXTENSIONS = new Set([
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
  "ico",
  "avif",
  "apng",
]);
const AUDIO_EXTENSIONS = new Set(["mp3", "wav", "ogg", "flac", "m4a", "aac", "opus"]);
const VIDEO_EXTENSIONS = new Set(["mp4", "webm", "mov", "m4v", "ogv"]);
const BINARY_EXTENSIONS = new Set([
  "zip",
  "tar",
  "gz",
  "tgz",
  "bz2",
  "xz",
  "7z",
  "rar",
  "zst",
  "wasm",
  "bin",
  "dat",
  "exe",
  "dll",
  "so",
  "dylib",
  "a",
  "o",
  "class",
  "jar",
  "pyc",
  "pyo",
  "db",
  "sqlite",
  "sqlite3",
  "ttf",
  "otf",
  "woff",
  "woff2",
  "eot",
  "icns",
  "psd",
  "ai",
  "sketch",
  "fig",
  "doc",
  "docx",
  "xls",
  "xlsx",
  "ppt",
  "pptx",
  "dmg",
  "iso",
  "apk",
  "ipa",
]);

const MIME_MAP: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  bmp: "image/bmp",
  ico: "image/x-icon",
  avif: "image/avif",
  apng: "image/apng",
  svg: "image/svg+xml",
  pdf: "application/pdf",
  mp3: "audio/mpeg",
  wav: "audio/wav",
  ogg: "audio/ogg",
  flac: "audio/flac",
  m4a: "audio/mp4",
  aac: "audio/aac",
  opus: "audio/opus",
  mp4: "video/mp4",
  webm: "video/webm",
  mov: "video/quicktime",
  m4v: "video/mp4",
  ogv: "video/ogg",
};

export function extensionOf(fileName: string): string {
  const base = fileName.split(/[\\/]/).pop() ?? fileName;
  const dot = base.lastIndexOf(".");
  if (dot <= 0 || dot === base.length - 1) return "";
  return base.slice(dot + 1).toLowerCase();
}

export function classifyFileName(fileName: string): FileKind {
  const ext = extensionOf(fileName);
  if (!ext) return "text";
  if (ext === "svg") return "svg";
  if (ext === "pdf") return "pdf";
  if (IMAGE_EXTENSIONS.has(ext)) return "image";
  if (AUDIO_EXTENSIONS.has(ext)) return "audio";
  if (VIDEO_EXTENSIONS.has(ext)) return "video";
  if (BINARY_EXTENSIONS.has(ext)) return "binary";
  return "text";
}

export function isBinaryKind(kind: FileKind): boolean {
  return kind !== "text";
}

export function mimeTypeForFile(fileName: string, bytes?: Uint8Array): string {
  const ext = extensionOf(fileName);
  if (ext && MIME_MAP[ext]) return MIME_MAP[ext]!;
  if (bytes) {
    const magic = detectMagicMime(bytes);
    if (magic) return magic;
  }
  return "application/octet-stream";
}

function startsWithBytes(bytes: Uint8Array, prefix: number[], offset = 0): boolean {
  if (bytes.length < offset + prefix.length) return false;
  for (let i = 0; i < prefix.length; i += 1) {
    if (bytes[offset + i] !== prefix[i]) return false;
  }
  return true;
}

function asciiAt(bytes: Uint8Array, offset: number, text: string): boolean {
  if (bytes.length < offset + text.length) return false;
  for (let i = 0; i < text.length; i += 1) {
    if (bytes[offset + i] !== text.charCodeAt(i)) return false;
  }
  return true;
}

export function detectMagicMime(bytes: Uint8Array): string | null {
  if (startsWithBytes(bytes, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "image/png";
  if (startsWithBytes(bytes, [0xff, 0xd8, 0xff])) return "image/jpeg";
  if (asciiAt(bytes, 0, "GIF87a") || asciiAt(bytes, 0, "GIF89a")) return "image/gif";
  if (asciiAt(bytes, 0, "RIFF") && asciiAt(bytes, 8, "WEBP")) return "image/webp";
  if (asciiAt(bytes, 0, "BM")) return "image/bmp";
  if (startsWithBytes(bytes, [0x00, 0x00, 0x01, 0x00])) return "image/x-icon";
  if (asciiAt(bytes, 0, "%PDF-")) return "application/pdf";
  if (asciiAt(bytes, 0, "RIFF") && asciiAt(bytes, 8, "WAVE")) return "audio/wav";
  if (asciiAt(bytes, 0, "fLaC")) return "audio/flac";
  if (asciiAt(bytes, 0, "OggS")) return "audio/ogg";
  if (asciiAt(bytes, 0, "ID3")) return "audio/mpeg";
  if (asciiAt(bytes, 4, "ftyp")) return "video/mp4";
  if (startsWithBytes(bytes, [0x1a, 0x45, 0xdf, 0xa3])) return "video/webm";
  return null;
}

export function detectMagicSignature(bytes: Uint8Array): string | null {
  if (!bytes.length) return "Empty (0 bytes)";
  if (startsWithBytes(bytes, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "PNG Image";
  if (startsWithBytes(bytes, [0xff, 0xd8, 0xff])) return "JPEG Image";
  if (asciiAt(bytes, 0, "GIF89a")) return "GIF89a Image";
  if (asciiAt(bytes, 0, "GIF87a")) return "GIF87a Image";
  if (asciiAt(bytes, 0, "RIFF") && asciiAt(bytes, 8, "WEBP")) return "WebP Image";
  if (asciiAt(bytes, 0, "RIFF") && asciiAt(bytes, 8, "WAVE")) return "WAV Audio";
  if (asciiAt(bytes, 0, "BM")) return "BMP Image";
  if (startsWithBytes(bytes, [0x00, 0x00, 0x01, 0x00])) return "ICO Icon";
  if (asciiAt(bytes, 0, "%PDF-")) return "PDF Document";
  if (startsWithBytes(bytes, [0x50, 0x4b, 0x03, 0x04])) return "ZIP Archive";
  if (startsWithBytes(bytes, [0x1f, 0x8b])) return "GZIP Archive";
  if (startsWithBytes(bytes, [0x28, 0xb5, 0x2f, 0xfd])) return "Zstandard Archive";
  if (startsWithBytes(bytes, [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c])) return "7-Zip Archive";
  if (startsWithBytes(bytes, [0x00, 0x61, 0x73, 0x6d])) return "WebAssembly Module";
  if (startsWithBytes(bytes, [0x7f, 0x45, 0x4c, 0x46])) return "ELF Binary";
  if (
    startsWithBytes(bytes, [0xcf, 0xfa, 0xed, 0xfe]) ||
    startsWithBytes(bytes, [0xfe, 0xed, 0xfa, 0xcf]) ||
    startsWithBytes(bytes, [0xca, 0xfe, 0xba, 0xbe])
  ) {
    return "Mach-O Binary";
  }
  if (startsWithBytes(bytes, [0x4d, 0x5a])) return "Windows PE / MZ";
  if (asciiAt(bytes, 0, "SQLite format 3\0")) return "SQLite 3 Database";
  if (asciiAt(bytes, 0, "wOF2")) return "WOFF2 Font";
  if (asciiAt(bytes, 0, "wOFF")) return "WOFF Font";
  if (asciiAt(bytes, 0, "OTTO")) return "OpenType Font";
  if (startsWithBytes(bytes, [0x00, 0x01, 0x00, 0x00, 0x00])) return "TrueType Font";
  if (asciiAt(bytes, 0, "fLaC")) return "FLAC Audio";
  if (asciiAt(bytes, 0, "OggS")) return "OGG Media";
  if (asciiAt(bytes, 0, "ID3")) return "MP3 Audio (ID3)";
  if (asciiAt(bytes, 4, "ftyp")) return "ISO Base Media (MP4 / AVIF / MOV)";
  if (startsWithBytes(bytes, [0x1a, 0x45, 0xdf, 0xa3])) return "EBML / WebM / Matroska";
  return null;
}

export function formatByteSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)} ${units[unit]}`;
}

export interface HexRow {
  offset: string;
  leftHex: string[];
  rightHex: string[];
  ascii: string;
}

export const HEX_BYTES_PER_ROW = 16;

export function buildHexRows(bytes: Uint8Array, startOffset: number, rowCount: number): HexRow[] {
  const rows: HexRow[] = [];
  const aligned = Math.max(0, Math.floor(startOffset / HEX_BYTES_PER_ROW) * HEX_BYTES_PER_ROW);
  for (let row = 0; row < rowCount; row += 1) {
    const base = aligned + row * HEX_BYTES_PER_ROW;
    if (base >= bytes.length) break;
    const leftHex: string[] = [];
    const rightHex: string[] = [];
    let ascii = "";
    for (let col = 0; col < HEX_BYTES_PER_ROW; col += 1) {
      const idx = base + col;
      if (idx < bytes.length) {
        const b = bytes[idx]!;
        const hex = b.toString(16).padStart(2, "0");
        if (col < 8) leftHex.push(hex);
        else rightHex.push(hex);
        ascii += b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : ".";
      } else {
        if (col < 8) leftHex.push("  ");
        else rightHex.push("  ");
        ascii += " ";
      }
    }
    rows.push({
      offset: base.toString(16).padStart(8, "0"),
      leftHex,
      rightHex,
      ascii,
    });
  }
  return rows;
}

export async function sha256Hex(bytes: Uint8Array): Promise<string | null> {
  if (typeof crypto === "undefined" || !crypto.subtle) return null;
  try {
    const copy = new Uint8Array(bytes.byteLength);
    copy.set(bytes);
    const digest = await crypto.subtle.digest("SHA-256", copy.buffer);
    return Array.from(new Uint8Array(digest))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
  } catch {
    return null;
  }
}

export function copyHexText(bytes: Uint8Array, maxBytes = 4096): string {
  const slice = bytes.subarray(0, Math.min(bytes.length, maxBytes));
  const rows = buildHexRows(slice, 0, Math.ceil(slice.length / HEX_BYTES_PER_ROW));
  return rows
    .map(
      (row) => `${row.offset}  ${row.leftHex.join(" ")}  ${row.rightHex.join(" ")}  |${row.ascii}|`,
    )
    .join("\n");
}
