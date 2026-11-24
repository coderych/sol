import { describe, expect, it } from "vite-plus/test";
import type { ProcessEntry } from "@sol/sdk";
import {
  PROTECTED_PROCESS_MESSAGE,
  extractFilterQuery,
  formatMemory,
  formatStartedAt,
  matchesProcess,
  normalizeAutoRefresh,
  parseQuery,
  parseStartedAt,
  portSummary,
  processKey,
  queryHint,
  sortProcesses,
  terminationHint,
  toServerQuery,
} from "../lib/process.js";

function makeProcess(
  values: Partial<ProcessEntry> & Pick<ProcessEntry, "pid" | "name">,
): ProcessEntry {
  return {
    startedAt: `windows-filetime:${values.pid}`,
    ports: [],
    portsAvailable: true,
    terminationAllowed: true,
    ...values,
  };
}

function port(portNumber: number, protocol: "tcp" | "udp" = "tcp") {
  return { port: portNumber, protocol, address: "127.0.0.1" };
}

const chrome = makeProcess({
  pid: 1200,
  name: "chrome",
  executableName: "chrome.exe",
  ports: [port(3000), port(3000, "udp"), port(9222)],
});

describe("parseQuery", () => {
  it("keeps numeric input as a fuzzy query with whitespace trimmed", () => {
    expect(parseQuery("3000")).toEqual({ text: "3000" });
    expect(parseQuery("  3000 ")).toEqual({ text: "3000" });
    expect(parseQuery("80")).toEqual({ text: "80" });
  });

  it("treats other text as a fuzzy query", () => {
    expect(parseQuery("chrome")).toEqual({ text: "chrome" });
    expect(parseQuery("  Google Chrome  ")).toEqual({ text: "Google Chrome" });
    expect(parseQuery("7-Zip")).toEqual({ text: "7-Zip" });
  });

  it("returns an empty query for blank input", () => {
    expect(parseQuery("")).toEqual({});
    expect(parseQuery("   ")).toEqual({});
  });
});

describe("extractFilterQuery", () => {
  it("removes launcher command words from the initial query", () => {
    expect(extractFilterQuery("kill chrome")).toBe("chrome");
    expect(extractFilterQuery("进程 3000")).toBe("3000");
    expect(extractFilterQuery("PROCESS nginx")).toBe("nginx");
    expect(extractFilterQuery("kill")).toBe("");
    expect(extractFilterQuery("chrome")).toBe("chrome");
    expect(extractFilterQuery("   ")).toBe("");
  });
});

describe("toServerQuery", () => {
  it("lets the client fuzzy-filter every field", () => {
    expect(toServerQuery("3000")).toEqual({});
    expect(toServerQuery("chrome")).toEqual({});
    expect(toServerQuery("  ")).toEqual({});
  });
});

describe("matchesProcess", () => {
  it("matches names case-insensitively as substrings or subsequences", () => {
    expect(matchesProcess(chrome, { text: "CHR" })).toBe(true);
    expect(matchesProcess(chrome, { text: "rome" })).toBe(true);
    expect(matchesProcess(chrome, { text: "crm" })).toBe(true);
    expect(matchesProcess(chrome, { text: "edge" })).toBe(false);
  });

  it("matches the executable name when the display name differs", () => {
    expect(matchesProcess(chrome, { text: "chrome.exe" })).toBe(true);
  });

  it("matches partial ports and partial PIDs", () => {
    expect(matchesProcess(chrome, { text: "300" })).toBe(true);
    expect(matchesProcess(chrome, { text: "922" })).toBe(true);
    expect(matchesProcess(chrome, { text: "120" })).toBe(true);
    expect(matchesProcess(chrome, { text: "999" })).toBe(false);
  });

  it("shows everything for an empty query", () => {
    expect(matchesProcess(chrome, {})).toBe(true);
  });

  it("does not expose ports on a process whose port table was unavailable", () => {
    const hidden = makeProcess({ pid: 20, name: "worker", portsAvailable: false });
    expect(matchesProcess(hidden, { text: "3000" })).toBe(false);
    expect(matchesProcess(hidden, { text: "work" })).toBe(true);
  });
});

describe("portSummary", () => {
  it("lists unique ports with protocol labels", () => {
    expect(portSummary([port(3000), port(3000), port(3000, "udp"), port(9222)])).toBe(
      "3000 TCP/UDP、9222 TCP",
    );
  });

  it("handles processes without ports and unavailable port tables", () => {
    expect(portSummary([])).toBe("无端口");
    expect(portSummary([], false)).toBe("端口不可用");
    expect(portSummary([port(3000)], false)).toBe("端口不可用");
  });
});

describe("sortProcesses", () => {
  it("sorts protected processes last, then by name, then by pid", () => {
    const entries = [
      makeProcess({ pid: 3, name: "zeta", terminationAllowed: false }),
      makeProcess({ pid: 2, name: "beta" }),
      makeProcess({ pid: 1, name: "Alpha" }),
      makeProcess({ pid: 4, name: "alpha" }),
      makeProcess({ pid: 0, name: "Alpha", terminationAllowed: false }),
    ];
    expect(sortProcesses(entries).map((entry) => entry.pid)).toEqual([1, 4, 2, 0, 3]);
    expect(entries.map((entry) => entry.pid)).toEqual([3, 2, 1, 4, 0]);
  });
});

describe("terminationHint", () => {
  it("explains why protected processes cannot be terminated", () => {
    expect(terminationHint(chrome)).toBeNull();
    expect(
      terminationHint(makeProcess({ pid: 4, name: "System", terminationAllowed: false })),
    ).toBe(PROTECTED_PROCESS_MESSAGE);
  });
});

describe("normalizeAutoRefresh", () => {
  it("clamps the setting to the supported range", () => {
    expect(normalizeAutoRefresh(5)).toBe(5);
    expect(normalizeAutoRefresh(0)).toBe(0);
    expect(normalizeAutoRefresh(45)).toBe(30);
    expect(normalizeAutoRefresh(-2)).toBe(0);
    expect(normalizeAutoRefresh(2.9)).toBe(2);
    expect(normalizeAutoRefresh("7")).toBe(7);
  });

  it("falls back to five seconds for unusable values", () => {
    expect(normalizeAutoRefresh(undefined)).toBe(5);
    expect(normalizeAutoRefresh(null)).toBe(5);
    expect(normalizeAutoRefresh("fast")).toBe(5);
    expect(normalizeAutoRefresh(Number.NaN)).toBe(5);
  });
});

describe("formatMemory", () => {
  it("formats working set sizes with a stable unit", () => {
    expect(formatMemory(1536 * 1024)).toBe("1.5 MB");
    expect(formatMemory(412 * 1024 * 1024)).toBe("412 MB");
    expect(formatMemory(2.5 * 1024 * 1024 * 1024)).toBe("2.50 GB");
  });

  it("shows a placeholder when the host could not read memory", () => {
    expect(formatMemory(undefined)).toBe("—");
    expect(formatMemory(null)).toBe("—");
    expect(formatMemory(0)).toBe("—");
    expect(formatMemory(Number.NaN)).toBe("—");
  });
});

describe("queryHint", () => {
  it("describes the fuzzy query", () => {
    expect(queryHint({ text: "3000" })).toBe("匹配名称、PID 或端口：3000");
    expect(queryHint({ text: "chrome" })).toBe("匹配名称、PID 或端口：chrome");
    expect(queryHint({})).toBe("全部进程");
  });
});

describe("processKey", () => {
  it("combines pid and birth identifier", () => {
    expect(processKey({ pid: 10, startedAt: "windows-filetime:20" })).toBe(
      "10:windows-filetime:20",
    );
  });
});

describe("startedAt formatting", () => {
  it("parses Windows file times and macOS process times", () => {
    expect(parseStartedAt("windows-filetime:133485408000000000")?.toISOString()).toBe(
      "2024-01-01T00:00:00.000Z",
    );
    expect(parseStartedAt("macos-proc:1700000000:250000")?.toISOString()).toBe(
      "2023-11-14T22:13:20.250Z",
    );
  });

  it("returns no date for Linux ticks or malformed identifiers", () => {
    expect(parseStartedAt("linux-proc:5c5d0f3e-2158-4476-9813-9b076af7856f:12345")).toBeNull();
    expect(parseStartedAt("macos-proc:1:1000000")).toBeNull();
    expect(parseStartedAt("windows-filetime:not-a-number")).toBeNull();
    expect(formatStartedAt("unknown")).toBe("启动时间未知");
  });
});
