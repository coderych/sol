import type { CodeToken } from "@sol/ui";

export interface LanguageOption {
  id: string;
  label: string;
  aliases: readonly string[];
  family:
    | "js"
    | "python"
    | "rust"
    | "go"
    | "c"
    | "sql"
    | "css"
    | "html"
    | "json"
    | "yaml"
    | "shell"
    | "markdown"
    | "diff"
    | "plain";
}

export const CODE_LANGUAGES: readonly LanguageOption[] = [
  { id: "", label: "纯文本", aliases: ["text", "txt", "plain", "plaintext"], family: "plain" },
  { id: "ts", label: "TypeScript", aliases: ["typescript", "tsx", "mts", "cts"], family: "js" },
  {
    id: "js",
    label: "JavaScript",
    aliases: ["javascript", "jsx", "mjs", "cjs", "node"],
    family: "js",
  },
  { id: "python", label: "Python", aliases: ["py", "python3", "py3"], family: "python" },
  { id: "rust", label: "Rust", aliases: ["rs"], family: "rust" },
  { id: "go", label: "Go", aliases: ["golang"], family: "go" },
  { id: "java", label: "Java", aliases: ["kotlin", "kt", "scala"], family: "c" },
  { id: "cpp", label: "C++", aliases: ["c++", "cc", "cxx", "hpp", "c", "h"], family: "c" },
  { id: "csharp", label: "C#", aliases: ["cs", "c#"], family: "c" },
  { id: "html", label: "HTML", aliases: ["xml", "svg", "xhtml"], family: "html" },
  { id: "vue", label: "Vue", aliases: ["svelte", "astro"], family: "html" },
  { id: "css", label: "CSS", aliases: ["scss", "sass", "less"], family: "css" },
  { id: "json", label: "JSON", aliases: ["jsonc", "json5"], family: "json" },
  { id: "yaml", label: "YAML", aliases: ["yml", "toml", "ini"], family: "yaml" },
  {
    id: "bash",
    label: "Shell / Bash",
    aliases: ["sh", "zsh", "shell", "fish", "powershell", "ps1", "cmd"],
    family: "shell",
  },
  {
    id: "sql",
    label: "SQL",
    aliases: ["mysql", "postgresql", "postgres", "sqlite"],
    family: "sql",
  },
  { id: "markdown", label: "Markdown", aliases: ["md", "mdx"], family: "markdown" },
  { id: "diff", label: "Diff", aliases: ["patch"], family: "diff" },
  { id: "dockerfile", label: "Dockerfile", aliases: ["docker"], family: "shell" },
  { id: "swift", label: "Swift", aliases: [], family: "c" },
  { id: "php", label: "PHP", aliases: [], family: "c" },
  { id: "ruby", label: "Ruby", aliases: ["rb"], family: "python" },
];

const OPTION_BY_KEY = new Map<string, LanguageOption>();
for (const option of CODE_LANGUAGES) {
  if (option.id) OPTION_BY_KEY.set(option.id.toLowerCase(), option);
  for (const alias of option.aliases) {
    OPTION_BY_KEY.set(alias.toLowerCase(), option);
  }
}

export function resolveLanguageOption(raw: string): LanguageOption | null {
  const key = raw.trim().toLowerCase();
  if (!key) return CODE_LANGUAGES[0]!;
  return OPTION_BY_KEY.get(key) ?? null;
}

export function languageDisplayLabel(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "纯文本";
  return resolveLanguageOption(trimmed)?.label ?? trimmed;
}

export function filterLanguages(query: string): LanguageOption[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...CODE_LANGUAGES];
  return CODE_LANGUAGES.filter((option) => {
    if (option.id.toLowerCase().includes(needle)) return true;
    if (option.label.toLowerCase().includes(needle)) return true;
    return option.aliases.some((alias) => alias.toLowerCase().includes(needle));
  });
}

type Rule = [pattern: string, className: string, flags?: string];

const JS_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["`(?:\\\\.|[^`\\\\])*`", "c-string"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'(?:\\\\.|[^'\\\\])*'", "c-string"],
  ["\\b(?:0x[\\da-f]+|0b[01]+|0o[0-7]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?)n?\\b", "c-number", "i"],
  ["\\b(?:true|false|null|undefined|NaN|Infinity|this|super)\\b", "c-literal"],
  [
    "\\b(?:await|async|break|case|catch|class|const|continue|debugger|default|delete|do|else|enum|export|extends|finally|for|from|function|get|if|implements|import|in|instanceof|interface|let|new|of|package|private|protected|public|readonly|return|satisfies|set|static|switch|throw|try|type|typeof|var|void|while|with|yield|as|declare|namespace|abstract|keyof|infer|override)\\b",
    "c-keyword",
  ],
  ["\\b[A-Za-z_$][\\w$]*(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
];

const PYTHON_RULES: Rule[] = [
  ["#[^\\n]*", "c-comment"],
  ["\"\"\"[\\s\\S]*?\"\"\"|'''[\\s\\S]*?'''", "c-string"],
  ['[frbuFRBU]?"(?:\\\\.|[^"\\\\\\n])*"', "c-string"],
  ["[frbuFRBU]?'(?:\\\\.|[^'\\\\\\n])*'", "c-string"],
  ["@[A-Za-z_][\\w.]*", "c-attr"],
  ["\\b(?:0x[\\da-f]+|0b[01]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?)\\b", "c-number", "i"],
  ["\\b(?:True|False|None|self|cls)\\b", "c-literal"],
  [
    "\\b(?:and|as|assert|async|await|break|case|class|continue|def|del|elif|else|except|finally|for|from|global|if|import|in|is|lambda|match|nonlocal|not|or|pass|raise|return|try|while|with|yield|end|do|module|require)\\b",
    "c-keyword",
  ],
  ["\\b[A-Za-z_][\\w]*(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%:@]+", "c-op"],
];

const RUST_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["#!?\\[[^\\]]*\\]", "c-attr"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'(?:\\\\.|[^'\\\\])'", "c-string"],
  ["'[a-zA-Z_][\\w]*", "c-attr"],
  [
    "\\b(?:0x[\\da-f_]+|0b[01_]+|\\d[\\d_]*(?:\\.\\d[\\d_]*)?(?:[iu](?:8|16|32|64|128|size)|f(?:32|64))?)\\b",
    "c-number",
    "i",
  ],
  ["\\b(?:true|false|self|Self|Some|None|Ok|Err)\\b", "c-literal"],
  [
    "\\b(?:as|async|await|break|const|continue|crate|dyn|else|enum|extern|fn|for|if|impl|in|let|loop|match|mod|move|mut|pub|ref|return|static|struct|super|trait|type|unsafe|use|where|while)\\b",
    "c-keyword",
  ],
  ["\\b[A-Za-z_][\\w]*!?(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
];

const GO_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["`[^`]*`", "c-string"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'(?:\\\\.|[^'\\\\])'", "c-string"],
  ["\\b(?:0x[\\da-f]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?)\\b", "c-number", "i"],
  ["\\b(?:true|false|nil|iota)\\b", "c-literal"],
  [
    "\\b(?:break|case|chan|const|continue|default|defer|else|fallthrough|for|func|go|goto|if|import|interface|map|package|range|return|select|struct|switch|type|var)\\b",
    "c-keyword",
  ],
  ["\\b[A-Za-z_][\\w]*(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
];

const C_FAMILY_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["^\\s*#[a-zA-Z]+[^\\n]*", "c-attr"],
  ["@[A-Za-z_][\\w]*", "c-attr"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'(?:\\\\.|[^'\\\\])*'", "c-string"],
  ["\\b(?:0x[\\da-f]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?[fFdDlLuU]*)\\b", "c-number", "i"],
  ["\\b(?:true|false|null|nullptr|nil|NULL|this|super)\\b", "c-literal"],
  [
    "\\b(?:abstract|async|auto|await|bool|break|byte|case|catch|char|class|const|constexpr|continue|default|do|double|else|enum|explicit|extends|extern|final|finally|float|for|foreach|func|guard|if|implements|import|in|inline|int|interface|internal|let|long|namespace|new|noexcept|operator|override|package|private|protected|public|return|short|signed|sizeof|static|struct|switch|template|throw|throws|try|typedef|typename|unsigned|using|val|var|virtual|void|volatile|while)\\b",
    "c-keyword",
  ],
  ["\\b[A-Za-z_][\\w]*(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
];

const SQL_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["--[^\\n]*", "c-comment"],
  ["'(?:''|[^'])*'", "c-string"],
  ['"(?:""|[^"])*"', "c-attr"],
  ["\\b\\d+(?:\\.\\d+)?\\b", "c-number"],
  ["\\b(?:TRUE|FALSE|NULL)\\b", "c-literal", "i"],
  [
    "\\b(?:SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|CREATE|ALTER|DROP|TABLE|INDEX|VIEW|JOIN|INNER|LEFT|RIGHT|FULL|OUTER|CROSS|ON|AS|AND|OR|NOT|IN|IS|LIKE|ILIKE|BETWEEN|ORDER|BY|GROUP|HAVING|LIMIT|OFFSET|UNION|ALL|DISTINCT|CASE|WHEN|THEN|ELSE|END|PRIMARY|KEY|FOREIGN|REFERENCES|UNIQUE|DEFAULT|CHECK|CONSTRAINT|BEGIN|COMMIT|ROLLBACK|WITH|RECURSIVE|RETURNING|ASC|DESC|EXISTS)\\b",
    "c-keyword",
    "i",
  ],
  ["\\b[A-Za-z_][\\w]*(?=\\s*\\()", "c-func"],
  ["[(),.;=<>!+\\-*/]+", "c-op"],
];

const CSS_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["\"(?:\\\\.|[^\"\\\\])*\"|'(?:\\\\.|[^'\\\\])*'", "c-string"],
  [
    "(?:#[0-9a-f]{3,8}|\\b\\d+(?:\\.\\d+)?(?:px|rem|em|%|s|ms|deg|vh|vw|dvh|fr|ch)?)\\b",
    "c-number",
    "i",
  ],
  ["--[\\w-]+", "c-attr"],
  ["[-a-z]+(?=\\s*:)", "c-keyword", "i"],
  ["@[\\w-]+", "c-literal"],
  ["[{}();:,>+~]+", "c-op"],
];

const HTML_RULES: Rule[] = [
  ["<!--[\\s\\S]*?-->", "c-comment"],
  ["<\\/?[\\w:-]+", "c-tag"],
  ["[\\w:@.#-]+(?=\\s*=)", "c-attr"],
  ["\"(?:\\\\.|[^\"\\\\])*\"|'(?:\\\\.|[^'\\\\])*'", "c-string"],
  ["\\/?>", "c-tag"],
];

const JSON_RULES: Rule[] = [
  ["\\/\\/[^\\n]*", "c-comment"],
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ['"(?:\\\\.|[^"\\\\])*"(?=\\s*:)', "c-attr"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["-?\\b\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?\\b", "c-number", "i"],
  ["\\b(?:true|false|null)\\b", "c-literal"],
  ["[{}[\\]:,]+", "c-op"],
];

const YAML_RULES: Rule[] = [
  ["#[^\\n]*", "c-comment"],
  ["\"(?:\\\\.|[^\"\\\\])*\"|'(?:\\\\.|[^'\\\\])*'", "c-string"],
  ["^\\s*\\[[^\\]\\n]+\\]", "c-tag"],
  ["^\\s*[\\w.-]+(?=\\s*[:=])", "c-attr"],
  ["\\b(?:true|false|null|yes|no|on|off)\\b", "c-literal", "i"],
  ["\\b\\d+(?:\\.\\d+)?\\b", "c-number"],
  ["[:=\\-[\\]{},]+", "c-op"],
];

const SHELL_RULES: Rule[] = [
  ["#[^\\n]*", "c-comment"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'[^']*'", "c-string"],
  ["\\$(?:\\{[^}]+\\}|[A-Za-z_][\\w]*|\\d+|[@*?#])", "c-attr"],
  [
    "\\b(?:if|then|else|elif|fi|for|in|do|done|while|until|case|esac|function|return|export|local|readonly|source|alias|unalias|set|unset|exit|echo|printf|cd|pwd|ls|cat|grep|sed|awk|find|xargs|curl|wget|git|npm|pnpm|yarn|vp|cargo|docker|FROM|RUN|CMD|COPY|ADD|ENV|WORKDIR|EXPOSE|ENTRYPOINT|ARG)\\b",
    "c-keyword",
  ],
  ["\\s--?[A-Za-z0-9][\\w-]*", "c-func"],
  ["\\b\\d+(?:\\.\\d+)?\\b", "c-number"],
  ["[|&;<>()]+", "c-op"],
];

const MARKDOWN_RULES: Rule[] = [
  ["^#{1,6} [^\\n]*", "c-keyword"],
  ["`[^`\\n]*`", "c-string"],
  ["\\*\\*[^*\\n]+\\*\\*", "c-literal"],
  ["^\\s*(?:[-*+]|\\d+\\.) ", "c-op"],
  ["^\\s*>[^\\n]*", "c-comment"],
  ["!?\\[[^\\]\\n]*\\]\\([^)\\n]*\\)", "c-func"],
];

const DIFF_RULES: Rule[] = [
  ["^@@[^\\n]*@@[^\\n]*", "c-attr"],
  ["^(?:\\+\\+\\+|---|diff |index )[^\\n]*", "c-keyword"],
  ["^\\+[^\\n]*", "c-string"],
  ["^-[^\\n]*", "c-tag"],
];

const FAMILY_RULES: Record<Exclude<LanguageOption["family"], "plain">, Rule[]> = {
  js: JS_RULES,
  python: PYTHON_RULES,
  rust: RUST_RULES,
  go: GO_RULES,
  c: C_FAMILY_RULES,
  sql: SQL_RULES,
  css: CSS_RULES,
  html: HTML_RULES,
  json: JSON_RULES,
  yaml: YAML_RULES,
  shell: SHELL_RULES,
  markdown: MARKDOWN_RULES,
  diff: DIFF_RULES,
};

const COMPILED_RULES: Record<string, Array<[RegExp, string]>> = Object.fromEntries(
  Object.entries(FAMILY_RULES).map(([family, rules]) => [
    family,
    rules.map(([pattern, className, flags = ""]) => [new RegExp(pattern, `${flags}my`), className]),
  ]),
);

const ESCAPE_HTML: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => ESCAPE_HTML[char]!);
}

/** 整块代码词法着色（支持跨行块注释、多行字符串与多语言族），返回全局偏移区间。 */
export function tokenizeCodeBlock(code: string, language = ""): CodeToken[] {
  const option = resolveLanguageOption(language);
  if (!option || option.family === "plain" || !code) return [];
  const rules = COMPILED_RULES[option.family];
  if (!rules) return [];

  const tokens: CodeToken[] = [];
  let index = 0;
  const len = code.length;
  while (index < len) {
    const ch = code.charCodeAt(index);
    if (ch === 32 || ch === 9 || ch === 10 || ch === 13) {
      index += 1;
      continue;
    }
    let bestLength = 0;
    let bestClass = "";
    for (const [pattern, className] of rules) {
      pattern.lastIndex = index;
      const match = pattern.exec(code);
      if (match && match[0].length > bestLength) {
        bestLength = match[0].length;
        bestClass = className;
      }
    }
    if (bestLength > 0) {
      tokens.push({ from: index, to: index + bestLength, className: bestClass });
      index += bestLength;
    } else {
      index += 1;
    }
  }
  return tokens;
}

/** 把整段代码渲染成带 `.c-*` 样式的高亮 HTML（供阅读模式复用）。 */
export function highlightCodeBlock(code: string, language = ""): string {
  if (!code) return "";
  const tokens = tokenizeCodeBlock(code, language);
  if (!tokens.length) return escapeHtml(code);
  let out = "";
  let cursor = 0;
  for (const token of tokens) {
    if (token.from > cursor) {
      out += escapeHtml(code.slice(cursor, token.from));
    }
    out += `<span class="${token.className}">${escapeHtml(code.slice(token.from, token.to))}</span>`;
    cursor = token.to;
  }
  if (cursor < code.length) {
    out += escapeHtml(code.slice(cursor));
  }
  return out;
}
