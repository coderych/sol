/** 语言别名 → 高亮族。只做轻量着色，不追求完整语法解析。 */
const LANGUAGE_FAMILY: Record<string, "js" | "css" | "html" | "shell" | "markdown"> = {
  js: "js",
  javascript: "js",
  jsx: "js",
  mjs: "js",
  cjs: "js",
  ts: "js",
  typescript: "js",
  tsx: "js",
  json: "js",
  jsonc: "js",
  rs: "js",
  rust: "js",
  py: "js",
  python: "js",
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

const JS_KEYWORDS =
  "await|async|break|case|catch|class|const|continue|default|delete|do|else|enum|export|extends|finally|for|from|function|if|implements|import|in|instanceof|interface|let|new|of|return|satisfies|static|super|switch|throw|try|type|typeof|var|void|while|yield|as|declare|namespace|readonly|private|public|protected|abstract|keyof|infer|def|fn|pub|mut|impl|struct|trait|match|use|mod|crate|self|None|True|False";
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

export interface CodeToken {
  from: number;
  to: number;
  className: string;
}

/** 返回整段代码的高亮偏移区间（可用于 ProseMirror Decoration 等）。 */
export function tokenizeCode(code: string, language = ""): CodeToken[] {
  const family = LANGUAGE_FAMILY[language.trim().toLowerCase()];
  if (!family || !code) return [];
  const rules = STICKY[family];
  if (!rules) return [];
  const tokens: CodeToken[] = [];
  const lines = code.split("\n");
  let baseOffset = 0;
  for (const line of lines) {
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
        tokens.push({
          from: baseOffset + index,
          to: baseOffset + index + bestLength,
          className: bestClass,
        });
        index += bestLength;
        continue;
      }
      index += 1;
    }
    baseOffset += line.length + 1;
  }
  return tokens;
}

/** 把一行代码转成带样式的 HTML（转义后用于 v-html）。 */
export function highlightLine(line: string, language = ""): string {
  if (!line) return "";
  const tokens = tokenizeCode(line, language);
  if (tokens.length === 0) return escapeHtml(line);
  let out = "";
  let cursor = 0;
  for (const token of tokens) {
    if (token.from > cursor) {
      out += escapeHtml(line.slice(cursor, token.from));
    }
    out += `<span class="${token.className}">${escapeHtml(line.slice(token.from, token.to))}</span>`;
    cursor = token.to;
  }
  if (cursor < line.length) {
    out += escapeHtml(line.slice(cursor));
  }
  return out;
}
