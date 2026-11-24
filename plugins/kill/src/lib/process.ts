import type { ProcessEntry, ProcessQuery } from "@sol/sdk";

export interface ParsedProcessQuery {
  text?: string;
}

export interface ProcessKeySource {
  pid: number;
  startedAt: string;
}

export const PROTECTED_PROCESS_MESSAGE = "宿主保护的进程，无法结束";

const WINDOWS_TICKS_PER_MS = 10_000;
const WINDOWS_EPOCH_OFFSET_MS = 11_644_473_600_000;
const COMMAND_WORDS = new Set(["kill", "process", "processes", "进程", "进程管理"]);

export function processKey(entry: ProcessKeySource): string {
  return `${entry.pid}:${entry.startedAt}`;
}

export function parseQuery(text: string): ParsedProcessQuery {
  const trimmed = text.trim();
  return trimmed ? { text: trimmed } : {};
}

export function extractFilterQuery(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) return "";
  const [head, ...rest] = trimmed.split(/\s+/);
  if (head && COMMAND_WORDS.has(head.toLowerCase())) return rest.join(" ");
  return trimmed;
}

export function toServerQuery(_text: string): ProcessQuery {
  // 名称、PID 与端口都在客户端做模糊匹配，宿主预过滤会漏掉部分候选项。
  return {};
}

function fuzzyIncludes(text: string, needle: string): boolean {
  if (text.includes(needle)) return true;
  if (needle.length < 2) return false;
  let index = 0;
  for (const char of text) {
    if (char !== needle[index]) continue;
    index += 1;
    if (index === needle.length) return true;
  }
  return false;
}

export function matchesProcess(entry: ProcessEntry, query: ParsedProcessQuery): boolean {
  if (!query.text) return true;
  const needle = query.text.toLowerCase();
  const fields = [
    entry.name.toLowerCase(),
    (entry.executableName ?? "").toLowerCase(),
    String(entry.pid),
    ...entry.ports.map((item) => String(item.port)),
  ];
  return fields.some((field) => fuzzyIncludes(field, needle));
}

export function sortProcesses(entries: readonly ProcessEntry[]): ProcessEntry[] {
  return [...entries].sort((left, right) => {
    if (left.terminationAllowed !== right.terminationAllowed) {
      return left.terminationAllowed ? -1 : 1;
    }
    const byName = left.name.localeCompare(right.name, "en", { sensitivity: "base" });
    return byName !== 0 ? byName : left.pid - right.pid;
  });
}

export function portSummary(ports: ProcessEntry["ports"], portsAvailable = true): string {
  if (!portsAvailable) return "端口不可用";
  if (!ports.length) return "无端口";
  const protocolsByPort = new Map<number, Set<string>>();
  for (const item of ports) {
    const protocols = protocolsByPort.get(item.port) ?? new Set<string>();
    protocols.add(item.protocol.toUpperCase());
    protocolsByPort.set(item.port, protocols);
  }
  return [...protocolsByPort]
    .sort(([left], [right]) => left - right)
    .map(([port, protocols]) => `${port} ${[...protocols].sort().join("/")}`)
    .join("、");
}

export function formatMemory(bytes: number | null | undefined): string {
  if (bytes === undefined || bytes === null || !Number.isFinite(bytes) || bytes <= 0) return "—";
  const mib = bytes / (1024 * 1024);
  if (mib >= 1024) return `${(mib / 1024).toFixed(2)} GB`;
  if (mib >= 100) return `${Math.round(mib)} MB`;
  return `${mib.toFixed(1)} MB`;
}

export function queryHint(query: ParsedProcessQuery): string {
  return query.text ? `匹配名称、PID 或端口：${query.text}` : "全部进程";
}

export function terminationHint(entry: Pick<ProcessEntry, "terminationAllowed">): string | null {
  return entry.terminationAllowed ? null : PROTECTED_PROCESS_MESSAGE;
}

export function normalizeAutoRefresh(value: unknown, fallback = 5): number {
  const number =
    typeof value === "number"
      ? value
      : typeof value === "string" && value.trim()
        ? Number(value)
        : Number.NaN;
  if (!Number.isFinite(number)) return fallback;
  return Math.min(30, Math.max(0, Math.trunc(number)));
}

export function parseStartedAt(startedAt: string): Date | null {
  const windows = /^windows-filetime:(\d+)$/.exec(startedAt);
  if (windows) {
    const ticks = Number(windows[1]);
    const date = new Date(ticks / WINDOWS_TICKS_PER_MS - WINDOWS_EPOCH_OFFSET_MS);
    return Number.isNaN(date.getTime()) ? null : date;
  }
  const macos = /^macos-proc:(\d+):(\d+)$/.exec(startedAt);
  if (macos) {
    const seconds = Number(macos[1]);
    const microseconds = Number(macos[2]);
    if (microseconds >= 1_000_000) return null;
    const date = new Date(seconds * 1000 + microseconds / 1000);
    return Number.isNaN(date.getTime()) ? null : date;
  }
  return null;
}

const startedAtFormatter = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});

export function formatStartedAt(startedAt: string): string {
  const date = parseStartedAt(startedAt);
  return date ? startedAtFormatter.format(date) : "启动时间未知";
}
