/** 设置中保存的网站条目；id 由宿主生成，改名不会改变命令 ID。 */
export interface Site {
  id: string;
  name: string;
  url: string;
}

/** 过滤并提取有效的网站条目。 */
export function readSites(value: unknown): Site[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item) => {
    if (typeof item !== "object" || item === null) return [];
    const candidate = item as Record<string, unknown>;
    if (
      typeof candidate.id !== "string" ||
      typeof candidate.name !== "string" ||
      typeof candidate.url !== "string"
    ) {
      return [];
    }
    return [{ id: candidate.id, name: candidate.name, url: candidate.url }];
  });
}

export function findSite(sites: readonly Site[], id: string | undefined): Site | null {
  if (!id) return null;
  return sites.find((site) => site.id === id) ?? null;
}

/**
 * 补全协议并校验 http(s)。脚本运行在 QuickJS，没有 WHATWG `URL`，
 * 因此只用字符串解析；最终协议与地址仍由宿主打开前再次校验。
 */
export function normalizeSiteUrl(raw: string): string | null {
  const text = raw.trim();
  if (!text || /\s/.test(text)) return null;
  // 只把显式 `://` 或已知非 Web 协议当作协议；避免把 `localhost:5173` 误判为协议。
  const hasScheme =
    /^[a-z][a-z0-9+.-]*:\/\//i.test(text) ||
    /^(mailto|javascript|data|ftp|file|about):/i.test(text);
  const candidate = hasScheme ? text : `https://${text}`;
  const match = /^(https?):\/\/([^/?#]+)([^?#]*)(\?[^#]*)?(#.*)?$/i.exec(candidate);
  if (!match) return null;
  const authority = match[2]!;
  const host = authority.replace(/:\d{1,5}$/, "");
  if (!host) return null;
  const local = host === "localhost" || host === "127.0.0.1" || host === "[::1]";
  if (
    !host.includes(".") &&
    !host.startsWith("[") &&
    !(local && (hasScheme || authority.includes(":")))
  ) {
    return null;
  }
  return candidate;
}
