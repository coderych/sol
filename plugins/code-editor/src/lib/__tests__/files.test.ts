import { describe, expect, it } from "vite-plus/test";
import {
  buildHexRows,
  classifyFileName,
  detectMagicSignature,
  formatByteSize,
  mimeTypeForFile,
} from "../files.js";

describe("files classification and binary inspection", () => {
  it("classifies code, images, svg, pdf, media, and binary files", () => {
    expect(classifyFileName("src/main.ts")).toBe("text");
    expect(classifyFileName("Dockerfile")).toBe("text");
    expect(classifyFileName("logo.png")).toBe("image");
    expect(classifyFileName("photo.WEBP")).toBe("image");
    expect(classifyFileName("diagram.svg")).toBe("svg");
    expect(classifyFileName("spec.pdf")).toBe("pdf");
    expect(classifyFileName("voice.mp3")).toBe("audio");
    expect(classifyFileName("demo.mp4")).toBe("video");
    expect(classifyFileName("app.wasm")).toBe("binary");
    expect(classifyFileName("archive.zip")).toBe("binary");
  });

  it("detects common binary file signatures from magic bytes", () => {
    expect(
      detectMagicSignature(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])),
    ).toBe("PNG Image");
    expect(detectMagicSignature(new Uint8Array([0xff, 0xd8, 0xff, 0xe0]))).toBe("JPEG Image");
    expect(detectMagicSignature(new TextEncoder().encode("%PDF-1.7\n"))).toBe("PDF Document");
    expect(
      detectMagicSignature(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00])),
    ).toBe("WebAssembly Module");
    expect(
      mimeTypeForFile(
        "unknown.bin",
        new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      ),
    ).toBe("image/png");
  });

  it("builds aligned 16-byte hex + ASCII rows and formats byte sizes", () => {
    const prefix = new TextEncoder().encode("Hello, Sol!");
    const bytes = new Uint8Array([...prefix, 0x00, 0x01, 0xff, 0x41, 0x42, 0x43, 0x44]);
    const rows = buildHexRows(bytes, 0, 2);
    expect(rows).toHaveLength(2);
    expect(rows[0]?.offset).toBe("00000000");
    expect(rows[0]?.leftHex[0]).toBe("48");
    expect(rows[0]?.ascii).toBe("Hello, Sol!...AB");
    expect(rows[1]?.offset).toBe("00000010");
    expect(rows[1]?.leftHex.slice(0, 2)).toEqual(["43", "44"]);
    expect(rows[1]?.ascii.startsWith("CD")).toBe(true);

    expect(formatByteSize(512)).toBe("512 B");
    expect(formatByteSize(1536)).toBe("1.50 KB");
    expect(formatByteSize(3 * 1024 * 1024)).toBe("3.00 MB");
  });
});
