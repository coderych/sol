export type SearchEngine = "google" | "bing" | "baidu" | "duckduckgo";

export interface EngineSpec {
  label: string;
  base: string;
  aliases: string[];
}

export const ENGINES: Record<SearchEngine, EngineSpec> = {
  google: {
    label: "Google",
    base: "https://www.google.com/search?q=",
    aliases: ["google", "谷歌", "g"],
  },
  bing: {
    label: "必应",
    base: "https://www.bing.com/search?q=",
    aliases: ["bing", "必应"],
  },
  baidu: {
    label: "百度",
    base: "https://www.baidu.com/s?wd=",
    aliases: ["baidu", "百度"],
  },
  duckduckgo: {
    label: "DuckDuckGo",
    base: "https://duckduckgo.com/?q=",
    aliases: ["duckduckgo", "ddg"],
  },
};

export function stripAlias(query: string, aliases: string[]): string {
  const trimmed = query.trim();
  const lower = trimmed.toLowerCase();
  for (const alias of aliases) {
    if (!lower.startsWith(alias)) continue;
    const rest = trimmed.slice(alias.length);
    if (rest === "" || /^[\s:：]/.test(rest)) {
      return rest.replace(/^[\s:：]+/, "").trim();
    }
  }
  return trimmed;
}

export function searchUrl(engine: SearchEngine, query: string): string {
  return `${ENGINES[engine].base}${encodeURIComponent(query)}`;
}
