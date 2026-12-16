import { describe, expect, it } from "vite-plus/test";
import { compareVersions, isNewerVersion, versionParts } from "../plugin-version.js";

describe("plugin version comparison", () => {
  it("compares numeric segments instead of strings", () => {
    expect(isNewerVersion("0.1.10", "0.1.9")).toBe(true);
    expect(isNewerVersion("1.0.0", "0.9.9")).toBe(true);
    expect(isNewerVersion("0.1.0", "0.1.0")).toBe(false);
    expect(isNewerVersion("0.1.0", "0.1.1")).toBe(false);
    expect(compareVersions("0.1.0", "0.1")).toBe(0);
  });

  it("compares SemVer prerelease tags properly", () => {
    expect(compareVersions("1.0.0-beta.1", "1.0.0")).toBe(-1);
    expect(compareVersions("1.0.0", "1.0.0-beta.1")).toBe(1);
    expect(compareVersions("1.0.0-beta.1", "1.0.0-beta.2")).toBe(-1);
    expect(compareVersions("1.0.0-beta.2", "1.0.0-beta.10")).toBe(-1);
    expect(compareVersions("1.0.0-alpha", "1.0.0-beta")).toBe(-1);
    expect(compareVersions("1.0.0-beta.1", "1.0.0-beta.1")).toBe(0);
    expect(isNewerVersion("1.0.0", "1.0.0-rc.1")).toBe(true);
    expect(isNewerVersion("1.0.0-rc.2", "1.0.0-rc.1")).toBe(true);
  });

  it("parses segments defensively", () => {
    expect(versionParts("1.2.3")).toEqual([1, 2, 3]);
    expect(versionParts("1.x.3")).toEqual([1, 0, 3]);
  });
});
