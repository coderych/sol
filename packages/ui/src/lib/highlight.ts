/** 语言别名 → 高亮族。只做轻量着色，不追求完整语法解析。 */
const LANGUAGE_FAMILY: Record<string, "js" | "css" | "html" | "shell" | "markdown"> = {
  js: "js",
  jsx: "js",
  mjs: "js",
  cjs: "js",
  ts: "js",
  tsx: "js",
  json: "js",
  jsonc: "js",
  rs: "js",
  py: "js",
  go: "js",
  java: "js",
  c: "js",
  h: "js",
  cpp: "js",
  vue: "html",
  svelte: "html",
  html: "html",
  xml: "html",
  svg: "html",
  css: "css",
  scss: "css",
  less: "css",
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  shell: "shell",
  yml: "shell",
  yaml: "shell",
  toml: "shell",
  md: "markdown",
  markdown: "markdown",
};

const FILE_LANGUAGE: Record<string, string> = {
  ts: "ts",
  tsx: "tsx",
  js: "js",
  jsx: "jsx",
  mjs: "js",
  cjs: "js",
  json: "json",
  vue: "vue",
  css: "css",
  scss: "scss",
  less: "less",
  html: "html",
  htm: "html",
  md: "md",
  svg: "svg",
  yml: "yaml",
  yaml: "yaml",
  toml: "toml",
  rs: "rs",
  py: "py",
  go: "go",
  java: "java",
  sh: "sh",
};

/** 从文件名猜语言，用于给代码块和 diff 上色。 */
export function languageFromPath(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? "";
  if (!name.includes(".")) return "";
  return FILE_LANGUAGE[name.split(".").pop()!.toLowerCase()] ?? "";
}

const JS_KEYWORDS =
  "await|async|break|case|catch|class|const|continue|default|delete|do|else|enum|export|extends|finally|for|from|function|if|implements|import|in|instanceof|interface|let|new|of|return|satisfies|static|super|switch|throw|try|type|typeof|var|void|while|yield|as|declare|namespace|readonly|private|public|protected|abstract|keyof|infer";
const JS_LITERALS = "true|false|null|undefined|NaN|Infinity|this";

const ESCAPE: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => ESCAPE[char]!);
}

type Rule = [source: string, className: string, flags?: string];

const JS_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\\/\\/[^\\n]*", "c-comment"],
  ["`(?:\\\\.|[^`\\\\])*`", "c-string"],
  ['"(?:\\\\.|[^"\\\\])*"', "c-string"],
  ["'(?:\\\\.|[^'\\\\])*'", "c-string"],
  ["\\b(?:0x[\\da-f]+|\\d+(?:\\.\\d+)?(?:e[+-]?\\d+)?)\\b", "c-number", "i"],
  [`\\b(?:${JS_LITERALS})\\b`, "c-literal"],
  [`\\b(?:${JS_KEYWORDS})\\b`, "c-keyword"],
  ["\\b[A-Za-z_$][\\w$]*(?=\\s*\\()", "c-func"],
  ["[{}[\\]();,.<>=!&|+\\-*/%?:]+", "c-op"],
];

const CSS_RULES: Rule[] = [
  ["\\/\\*[\\s\\S]*?\\*\\/", "c-comment"],
  ["\"[^\"]*\"|'[^']*'", "c-string"],
  ["(?:#[0-9a-f]{3,8}|\\b\\d+(?:\\.\\d+)?(?:px|rem|em|%|s|ms|deg|vh|vw|fr)?)\\b", "c-number", "i"],
  ["--[\\w-]+", "c-attr"],
  ["[-a-z]+(?=\\s*:)", "c-keyword", "i"],
  ["@[\\w-]+", "c-literal"],
  ["[{}();:,]", "c-op"],
];

const HTML_RULES: Rule[] = [
  ["<!--[\\s\\S]*?-->", "c-comment"],
  ["<\\/?[\\w:-]+", "c-tag"],
  ["[\\w:-]+(?=\\s*=)", "c-attr"],
  ["\"[^\"]*\"|'[^']*'", "c-string"],
  [">", "c-tag"],
];

const SHELL_RULES: Rule[] = [
  ["#[^\\n]*", "c-comment"],
  ["\"[^\"]*\"|'[^']*'", "c-string"],
  ["^\\s*[\\w.-]+(?=:)", "c-keyword"],
  ["\\b\\d+(?:\\.\\d+)?\\b", "c-number"],
];

const MARKDOWN_RULES: Rule[] = [
  ["^#{1,6} [^\\n]*", "c-keyword"],
  ["`[^`]*`", "c-string"],
  ["\\*\\*[^*]+\\*\\*", "c-literal"],
  ["^[-*+] ", "c-op"],
  ["\\[[^\\]]*\\]\\([^)]*\\)", "c-func"],
];

const RULE_SETS: Record<string, Rule[]> = {
  js: JS_RULES,
  css: CSS_RULES,
  html: HTML_RULES,
  shell: SHELL_RULES,
  markdown: MARKDOWN_RULES,
};

const STICKY: Record<string, [RegExp, string][]> = Object.fromEntries(
  Object.entries(RULE_SETS).map(([family, rules]) => [
    family,
    rules.map(([source, className, flags = ""]) => [new RegExp(source, `${flags}y`), className]),
  ]),
);

/** 把一行代码转成带样式的 HTML（转义后用于 v-html）。 */
export function highlightLine(line: string, language = ""): string {
  const family = LANGUAGE_FAMILY[language.toLowerCase()];
  if (!family || !line) return escapeHtml(line);
  const rules = STICKY[family];
  if (!rules) return escapeHtml(line);
  let out = "";
  let index = 0;
  while (index < line.length) {
    let bestLength = 0;
    let bestClass = "";
    for (const [pattern, className] of rules) {
      pattern.lastIndex = index;
      const match = pattern.exec(line);
      if (match && match[0].length > bestLength) {
        bestLength = match[0].length;
        bestClass = className;
      }
    }
    if (bestLength > 0) {
      out += `<span class="${bestClass}">${escapeHtml(line.slice(index, index + bestLength))}</span>`;
      index += bestLength;
      continue;
    }
    const char = line[index]!;
    out += char === "\t" ? "\t" : escapeHtml(char);
    index += 1;
  }
  return out;
}
