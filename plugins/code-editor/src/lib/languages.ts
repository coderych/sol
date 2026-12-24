import { LanguageDescription, type LanguageSupport } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { extensionOf } from "./files.js";

export interface LanguageOption {
  id: string;
  label: string;
  shortLabel: string;
  /** 对应 @codemirror/language-data 中的语言名（小写），plain 表示纯文本无高亮。 */
  cmName: string | null;
  extensions: string[];
  accentColor: string;
}

export const AUTO_LANGUAGE_ID = "auto";

export const LANGUAGE_OPTIONS: LanguageOption[] = [
  {
    id: "plain",
    label: "Plain Text",
    shortLabel: "TXT",
    cmName: null,
    extensions: ["txt", "log", "env", "gitignore"],
    accentColor: "#9ca3af",
  },
  {
    id: "typescript",
    label: "TypeScript",
    shortLabel: "TS",
    cmName: "typescript",
    extensions: ["ts", "mts", "cts"],
    accentColor: "#3178c6",
  },
  {
    id: "tsx",
    label: "TSX",
    shortLabel: "TSX",
    cmName: "tsx",
    extensions: ["tsx"],
    accentColor: "#38bdf8",
  },
  {
    id: "javascript",
    label: "JavaScript",
    shortLabel: "JS",
    cmName: "javascript",
    extensions: ["js", "mjs", "cjs"],
    accentColor: "#eab308",
  },
  {
    id: "jsx",
    label: "JSX",
    shortLabel: "JSX",
    cmName: "jsx",
    extensions: ["jsx"],
    accentColor: "#f59e0b",
  },
  {
    id: "vue",
    label: "Vue",
    shortLabel: "VUE",
    cmName: "vue",
    extensions: ["vue"],
    accentColor: "#42b883",
  },
  {
    id: "json",
    label: "JSON",
    shortLabel: "JSON",
    cmName: "json",
    extensions: ["json", "jsonc", "jsonl"],
    accentColor: "#f59e0b",
  },
  {
    id: "markdown",
    label: "Markdown",
    shortLabel: "MD",
    cmName: "markdown",
    extensions: ["md", "markdown", "mdx"],
    accentColor: "#60a5fa",
  },
  {
    id: "html",
    label: "HTML",
    shortLabel: "HTML",
    cmName: "html",
    extensions: ["html", "htm"],
    accentColor: "#f97316",
  },
  {
    id: "css",
    label: "CSS",
    shortLabel: "CSS",
    cmName: "css",
    extensions: ["css"],
    accentColor: "#38bdf8",
  },
  {
    id: "scss",
    label: "SCSS",
    shortLabel: "SCSS",
    cmName: "scss",
    extensions: ["scss", "sass", "less"],
    accentColor: "#ec4899",
  },
  {
    id: "rust",
    label: "Rust",
    shortLabel: "RS",
    cmName: "rust",
    extensions: ["rs"],
    accentColor: "#ea580c",
  },
  {
    id: "python",
    label: "Python",
    shortLabel: "PY",
    cmName: "python",
    extensions: ["py", "pyi", "pyw"],
    accentColor: "#3b82f6",
  },
  {
    id: "go",
    label: "Go",
    shortLabel: "GO",
    cmName: "go",
    extensions: ["go"],
    accentColor: "#06b6d4",
  },
  {
    id: "java",
    label: "Java",
    shortLabel: "JAVA",
    cmName: "java",
    extensions: ["java"],
    accentColor: "#ef4444",
  },
  {
    id: "c",
    label: "C",
    shortLabel: "C",
    cmName: "c",
    extensions: ["c", "h"],
    accentColor: "#64748b",
  },
  {
    id: "cpp",
    label: "C++",
    shortLabel: "C++",
    cmName: "c++",
    extensions: ["cc", "cpp", "cxx", "hpp", "hh"],
    accentColor: "#6366f1",
  },
  {
    id: "csharp",
    label: "C#",
    shortLabel: "C#",
    cmName: "c#",
    extensions: ["cs"],
    accentColor: "#8b5cf6",
  },
  {
    id: "sql",
    label: "SQL",
    shortLabel: "SQL",
    cmName: "sql",
    extensions: ["sql"],
    accentColor: "#14b8a6",
  },
  {
    id: "yaml",
    label: "YAML",
    shortLabel: "YAML",
    cmName: "yaml",
    extensions: ["yml", "yaml"],
    accentColor: "#f43f5e",
  },
  {
    id: "toml",
    label: "TOML",
    shortLabel: "TOML",
    cmName: "toml",
    extensions: ["toml"],
    accentColor: "#a855f7",
  },
  {
    id: "xml",
    label: "XML / SVG",
    shortLabel: "XML",
    cmName: "xml",
    extensions: ["xml", "svg", "plist", "xhtml"],
    accentColor: "#fb923c",
  },
  {
    id: "shell",
    label: "Shell",
    shortLabel: "SH",
    cmName: "shell",
    extensions: ["sh", "bash", "zsh", "fish"],
    accentColor: "#22c55e",
  },
  {
    id: "dockerfile",
    label: "Dockerfile",
    shortLabel: "DOCK",
    cmName: "dockerfile",
    extensions: ["dockerfile"],
    accentColor: "#0ea5e9",
  },
  {
    id: "php",
    label: "PHP",
    shortLabel: "PHP",
    cmName: "php",
    extensions: ["php"],
    accentColor: "#818cf8",
  },
  {
    id: "ruby",
    label: "Ruby",
    shortLabel: "RB",
    cmName: "ruby",
    extensions: ["rb"],
    accentColor: "#e11d48",
  },
  {
    id: "swift",
    label: "Swift",
    shortLabel: "SWFT",
    cmName: "swift",
    extensions: ["swift"],
    accentColor: "#f97316",
  },
  {
    id: "kotlin",
    label: "Kotlin",
    shortLabel: "KT",
    cmName: "kotlin",
    extensions: ["kt", "kts"],
    accentColor: "#a855f7",
  },
  {
    id: "diff",
    label: "Diff",
    shortLabel: "DIFF",
    cmName: "diff",
    extensions: ["diff", "patch"],
    accentColor: "#84cc16",
  },
  {
    id: "ini",
    label: "INI / Config",
    shortLabel: "INI",
    cmName: "properties",
    extensions: ["ini", "cfg", "conf", "properties"],
    accentColor: "#94a3b8",
  },
];

const EXT_TO_LANGUAGE = new Map<string, string>();
for (const option of LANGUAGE_OPTIONS) {
  for (const ext of option.extensions) {
    EXT_TO_LANGUAGE.set(ext, option.id);
  }
}

const OPTION_BY_ID = new Map<string, LanguageOption>(LANGUAGE_OPTIONS.map((opt) => [opt.id, opt]));
const loadedCache = new Map<string, Promise<LanguageSupport | null>>();
const resolvedLanguageCache = new Map<string, LanguageSupport | null>();

export function getLoadedLanguageExtension(id: string): LanguageSupport | null | undefined {
  if (!id || id === "plain" || id === AUTO_LANGUAGE_ID) return null;
  return resolvedLanguageCache.get(id);
}

export function getLanguageOption(id: string): LanguageOption | null {
  return OPTION_BY_ID.get(id) ?? null;
}

export function detectLanguageId(fileName: string): string {
  const base = (fileName.split(/[\\/]/).pop() ?? fileName).toLowerCase();
  if (base === "dockerfile" || base.startsWith("dockerfile.")) return "dockerfile";
  if (base === "makefile" || base === "gnumakefile") return "shell";
  if (base === "cargo.lock") return "toml";
  if (base === ".bashrc" || base === ".zshrc" || base === ".profile") return "shell";
  if (base === ".gitignore" || base === ".npmrc" || base === ".editorconfig") return "ini";

  const ext = extensionOf(base);
  if (ext && EXT_TO_LANGUAGE.has(ext)) {
    return EXT_TO_LANGUAGE.get(ext)!;
  }

  const matched = LanguageDescription.matchFilename(languages, base);
  if (matched) {
    const byName = LANGUAGE_OPTIONS.find(
      (opt) => opt.cmName && opt.cmName === matched.name.toLowerCase(),
    );
    if (byName) return byName.id;
    return `cm:${matched.name.toLowerCase()}`;
  }
  return "plain";
}

/**
 * 基于文本特征自动推断语言（用于即开即写的速记草稿或无扩展名文件）。
 * 只在特征足够明确时切换高亮，避免误判普通中文/英文速记。
 */
export function detectLanguageFromContent(text: string): string {
  if (!text) return "plain";
  const headSample = text.slice(0, 8192).trimStart();
  if (!headSample) return "plain";

  // 1. JSON：小文本尝试精确 JSON.parse，超大文本直接按头部结构快速判断，避免阻塞主线程
  if (headSample.startsWith("{") || headSample.startsWith("[")) {
    if (text.length <= 64 * 1024) {
      const fullTrimmed = text.trim();
      if (
        (fullTrimmed.startsWith("{") && fullTrimmed.endsWith("}")) ||
        (fullTrimmed.startsWith("[") && fullTrimmed.endsWith("]"))
      ) {
        try {
          const parsed: unknown = JSON.parse(fullTrimmed);
          if (parsed !== null && typeof parsed === "object") return "json";
        } catch {
          // 继续用特征规则兜底（如正在编辑的半截 JSON 或带尾逗号）
        }
      }
    }
    const head = headSample.slice(0, 4096);
    if (
      /^\{\s*"[^"\n]+"\s*:/.test(head) ||
      /^\[\s*(?:\{\s*"[^"\n]+"\s*:|"[^"\n]*"|-?\d|true|false|null)/.test(head)
    ) {
      return "json";
    }
  }

  const trimmed = headSample;

  // 1b. 粘贴的部分 JSON 键值片段（例如连续多行 `"key": value,`）
  const jsonPropLines = trimmed
    .split(/\r?\n/)
    .filter((line) => /^\s*"[^"\n]+"\s*:\s*(?:"|-?\d|true|false|null|\{|\[)/.test(line));
  if (jsonPropLines.length >= 2) {
    return "json";
  }

  // 2. Shebang
  const firstLine = trimmed.split(/\r?\n/, 1)[0] ?? "";
  if (firstLine.startsWith("#!")) {
    if (/python/i.test(firstLine)) return "python";
    if (/(?:bash|zsh|sh)\b/i.test(firstLine)) return "shell";
    if (/(?:node|deno|bun)\b/i.test(firstLine)) return "javascript";
  }

  // 3. Diff / Patch
  if (/^(?:diff --git |--- .+\n\+\+\+ |@@ -\d+,\d+ \+\d+,\d+ @@)/m.test(trimmed)) {
    return "diff";
  }

  // 4. Vue SFC / HTML / XML / SVG
  if (/<template\b[\s\S]*<\/template>/.test(trimmed) && /<script\b/.test(trimmed)) {
    return "vue";
  }
  if (
    /^<!doctype\s+html/i.test(trimmed) ||
    /<(?:html|head|body|div|section|main|nav)\b/i.test(trimmed)
  ) {
    return "html";
  }
  if (/^<\?xml\b/i.test(trimmed) || /^<svg\b/i.test(trimmed)) {
    return "xml";
  }

  // 5. SQL
  if (
    /\b(?:SELECT\s+[\s\S]+?\s+FROM|INSERT\s+INTO|UPDATE\s+\w+\s+SET|DELETE\s+FROM|CREATE\s+(?:TABLE|INDEX|VIEW))\b/i.test(
      trimmed,
    )
  ) {
    return "sql";
  }

  // 6. Rust
  if (
    /\b(?:pub\s+)?(?:fn|struct|enum|trait|impl)\s+\w+/.test(trimmed) &&
    /(?:->|::|let\s+mut\b|use\s+\w+::|println!|Result<|Option<)/.test(trimmed)
  ) {
    return "rust";
  }

  // 7. Go
  if (/^package\s+\w+/m.test(trimmed) && /\bfunc\s+(?:\([^)]+\)\s*)?\w+\s*\(/.test(trimmed)) {
    return "go";
  }

  // 8. TypeScript / JavaScript
  if (
    /\b(?:interface\s+\w+|type\s+\w+\s*=|:\s*(?:string|number|boolean|unknown|void|Promise<))/.test(
      trimmed,
    ) &&
    /\b(?:export|import|const|let|function|return|async)\b/.test(trimmed)
  ) {
    return "typescript";
  }
  if (
    /\b(?:import\s+[\w*{}\s,]+\s+from\s+['"]|export\s+(?:default\s+)?(?:const|function|class)|const\s+\w+\s*=\s*(?:async\s*)?\([^)]*\)\s*=>|console\.log\()/.test(
      trimmed,
    )
  ) {
    return "javascript";
  }

  // 9. Python
  if (/^(?:def\s+\w+\s*\(|class\s+\w+(?:\([^)]*\))?:|from\s+[\w.]+\s+import\s+)/m.test(trimmed)) {
    return "python";
  }

  // 10. Dockerfile
  if (
    /^FROM\s+\S+/m.test(trimmed) &&
    /^(?:RUN|COPY|WORKDIR|ENV|EXPOSE|CMD|ENTRYPOINT)\s+/m.test(trimmed)
  ) {
    return "dockerfile";
  }

  // 11. CSS / SCSS
  if (
    /(?:^|\n)\s*(?::root|[.#][a-zA-Z_-][\w-]*|@media|@keyframes)\s*\{[\s\S]*?:[^;]+;/.test(trimmed)
  ) {
    return "css";
  }

  // 12. Shell commands
  if (
    /^(?:export\s+\w+=|curl\s+-|sudo\s+|pnpm\s+|npm\s+|cargo\s+|git\s+|docker\s+)/m.test(trimmed)
  ) {
    return "shell";
  }

  // 13. TOML
  if (
    /^\[[\w.-]+\]\s*$/m.test(trimmed) &&
    /^\w[\w.-]*\s*=\s*(?:"|'|\[|\d|true|false)/m.test(trimmed)
  ) {
    return "toml";
  }

  // 14. YAML (multi-line key: value pairs without braces)
  const yamlLines = trimmed
    .split(/\r?\n/)
    .filter((line) => /^\s*[A-Za-z_][\w.-]*:\s*(?:\S.*)?$/.test(line));
  if (yamlLines.length >= 3 && !trimmed.includes(";")) {
    return "yaml";
  }

  // 15. Markdown
  if (
    /^(?:#{1,6}\s+\S|```[\w-]*|>\s+\S|[-*]\s+\[[ xX]\]\s+)/m.test(trimmed) ||
    (/\|[^|\n]+\|/.test(trimmed) && /\|\s*---/.test(trimmed))
  ) {
    return "markdown";
  }

  return "plain";
}

export function resolveEffectiveLanguage(languageId: string, content: string): string {
  if (languageId === AUTO_LANGUAGE_ID) {
    return detectLanguageFromContent(content);
  }
  return languageId || "plain";
}

export function languageLabel(id: string): string {
  if (id === AUTO_LANGUAGE_ID) return "自动检测";
  const found = OPTION_BY_ID.get(id);
  if (found) return found.label;
  if (id.startsWith("cm:")) {
    const raw = id.slice(3);
    const desc = LanguageDescription.matchLanguageName(languages, raw, true);
    return desc?.name ?? raw.toUpperCase();
  }
  return "Plain Text";
}

export function loadLanguageExtension(id: string): Promise<LanguageSupport | null> {
  if (!id || id === "plain" || id === AUTO_LANGUAGE_ID) return Promise.resolve(null);
  const existing = loadedCache.get(id);
  if (existing) return existing;

  const task = (async () => {
    const option = OPTION_BY_ID.get(id);
    const lookupName = option ? option.cmName : id.startsWith("cm:") ? id.slice(3) : id;
    if (!lookupName) {
      resolvedLanguageCache.set(id, null);
      return null;
    }
    const desc = LanguageDescription.matchLanguageName(languages, lookupName, true);
    if (!desc) {
      resolvedLanguageCache.set(id, null);
      return null;
    }
    try {
      const support = await desc.load();
      resolvedLanguageCache.set(id, support);
      return support;
    } catch {
      resolvedLanguageCache.set(id, null);
      return null;
    }
  })();

  loadedCache.set(id, task);
  return task;
}

export function tryFormatJson(
  text: string,
  indent = 2,
): { ok: true; value: string } | { ok: false; error: string } {
  try {
    const parsed: unknown = JSON.parse(text);
    return { ok: true, value: JSON.stringify(parsed, null, indent) + "\n" };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : "JSON 格式无效" };
  }
}

export function tryMinifyJson(
  text: string,
): { ok: true; value: string } | { ok: false; error: string } {
  try {
    const parsed: unknown = JSON.parse(text);
    return { ok: true, value: JSON.stringify(parsed) };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : "JSON 格式无效" };
  }
}
