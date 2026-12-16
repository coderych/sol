import MarkdownIt from "markdown-it";
import { isMap, isSeq, parseDocument } from "yaml";

export type TextFormat = "json" | "markdown" | "sql" | "xml" | "yaml";

export interface BeautifiedText {
  html?: string;
  code?: string;
}

const FORMAT_LABELS: Record<TextFormat, string> = {
  json: "JSON",
  markdown: "Markdown",
  sql: "SQL",
  xml: "XML",
  yaml: "YAML",
};

const markdown = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
});
// 禁止渲染远程图片，避免剪贴板 Markdown 中的跟踪像素发起未授权外链请求。
markdown.disable("image");
markdown.renderer.rules.link_open = (tokens, index, options, _env, self) => {
  const token = tokens[index];
  if (token.attrIndex("target") < 0) token.attrPush(["target", "_blank"]);
  if (token.attrIndex("rel") < 0) token.attrPush(["rel", "noreferrer noopener"]);
  return self.renderToken(tokens, index, options);
};

export function formatLabel(format: TextFormat): string {
  return FORMAT_LABELS[format];
}

export interface AnalyzedText {
  format: TextFormat;
  beautified: BeautifiedText | null;
}

export function analyzeText(text: string): AnalyzedText | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const json = parseJsonObject(trimmed);
  if (json.ok) {
    return { format: "json", beautified: { code: JSON.stringify(json.value, null, 2) } };
  }
  if (isXml(trimmed)) {
    return { format: "xml", beautified: safeBeautify(() => ({ code: formatXml(text) })) };
  }
  if (isSql(trimmed)) {
    return { format: "sql", beautified: safeBeautify(() => ({ code: formatSql(text) })) };
  }
  const yamlDoc = parseYamlDoc(trimmed);
  if (yamlDoc) {
    return {
      format: "yaml",
      beautified: safeBeautify(() => {
        const code = yamlDoc.toString({ indent: 2 });
        return code.trim() ? { code } : null;
      }),
    };
  }
  if (isMarkdown(trimmed)) {
    return {
      format: "markdown",
      beautified: safeBeautify(() => ({ html: markdown.render(text) })),
    };
  }
  return null;
}

function safeBeautify(fn: () => BeautifiedText | null): BeautifiedText | null {
  try {
    return fn();
  } catch {
    return null;
  }
}

function parseJsonObject(text: string): { ok: true; value: unknown } | { ok: false } {
  if (!text.startsWith("{") && !text.startsWith("[")) return { ok: false };
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" && value !== null ? { ok: true, value } : { ok: false };
  } catch {
    return { ok: false };
  }
}

function isXml(text: string): boolean {
  return /^<([A-Za-z_][\w.:-]*)(\s[^<>]*)?\/?>/.test(text);
}

const SQL_STARTERS = /^\s*(?:select|with|insert|update|delete|create|alter|drop|merge)\b/i;
const SQL_CLAUSES =
  /\b(?:from|where|group\s+by|order\s+by|having|limit|offset|join|on|values|into|set|returning|union)\b/i;

function isSql(text: string): boolean {
  if (!SQL_STARTERS.test(text)) return false;
  const withoutComments = text.replace(/--[^\n]*|\/\*[\s\S]*?\*\//g, " ");
  if (SQL_CLAUSES.test(withoutComments)) return true;
  return /;\s*$/.test(withoutComments);
}

function parseYamlDoc(text: string) {
  const doc = parseDocument(text);
  if (doc.errors.length) return null;
  const contents = doc.contents;
  if (isMap(contents) && (text.includes("\n") || text.startsWith("---"))) return doc;
  if (
    isSeq(contents) &&
    (text.startsWith("---") || contents.items.some((item: unknown) => isMap(item)))
  ) {
    return doc;
  }
  return null;
}

function isMarkdown(text: string): boolean {
  return [
    /^#{1,6}\s/m,
    /^```/m,
    /^>\s/m,
    /^\s*[-*+]\s+/m,
    /^\s*\d+\.\s+/m,
    /^\|.*\|$/m,
    /\*\*[^*\n]+\*\*/,
    /\[[^\]]+\]\([^)]+\)/,
    /`[^`\n]+`/,
  ].some((pattern) => pattern.test(text));
}

const XML_TOKEN = /<!\[CDATA\[[\s\S]*?\]\]>|<!--[\s\S]*?-->|<\?[\s\S]*?\?>|<\/?[^>]+>|[^<]+/g;

export function formatXml(text: string): string {
  const tokens = text.replace(/>\s*</g, "><").match(XML_TOKEN) ?? [];
  const lines: string[] = [];
  let depth = 0;
  for (const raw of tokens) {
    const token = raw.trim();
    if (!token) continue;
    const indent = "  ".repeat(depth);
    if (token.startsWith("</")) {
      depth = Math.max(0, depth - 1);
      lines.push(`${"  ".repeat(depth)}${token}`);
    } else if (token.startsWith("<?") || token.startsWith("<!") || token.endsWith("/>")) {
      lines.push(`${indent}${token}`);
    } else if (token.startsWith("<")) {
      lines.push(`${indent}${token}`);
      depth += 1;
    } else {
      lines.push(`${indent}${token}`);
    }
  }
  return lines.join("\n");
}

type SqlToken = { type: "word" | "string" | "comment" | "punct"; value: string };

const SQL_KEYWORDS = new Set([
  "select",
  "from",
  "where",
  "group",
  "by",
  "order",
  "having",
  "limit",
  "offset",
  "join",
  "left",
  "right",
  "inner",
  "outer",
  "full",
  "cross",
  "on",
  "using",
  "union",
  "all",
  "distinct",
  "insert",
  "into",
  "values",
  "update",
  "set",
  "delete",
  "with",
  "returning",
  "create",
  "alter",
  "drop",
  "table",
  "view",
  "index",
  "and",
  "or",
  "not",
  "null",
  "is",
  "in",
  "like",
  "between",
  "case",
  "when",
  "then",
  "else",
  "end",
  "as",
  "asc",
  "desc",
  "exists",
  "primary",
  "key",
  "foreign",
  "references",
  "default",
  "constraint",
  "unique",
]);

const SQL_BREAK_BEFORE = new Set([
  "select",
  "from",
  "where",
  "group",
  "order",
  "having",
  "limit",
  "offset",
  "join",
  "left",
  "right",
  "inner",
  "outer",
  "full",
  "cross",
  "on",
  "union",
  "insert",
  "update",
  "set",
  "delete",
  "values",
  "returning",
  "with",
]);

function tokenizeSql(text: string): SqlToken[] {
  const tokens: SqlToken[] = [];
  let index = 0;
  while (index < text.length) {
    const char = text[index]!;
    if (/\s/.test(char)) {
      index += 1;
      continue;
    }
    if (char === "-" && text[index + 1] === "-") {
      const end = text.indexOf("\n", index);
      tokens.push({ type: "comment", value: text.slice(index, end < 0 ? undefined : end) });
      index = end < 0 ? text.length : end + 1;
      continue;
    }
    if (char === "/" && text[index + 1] === "*") {
      const end = text.indexOf("*/", index + 2);
      tokens.push({
        type: "comment",
        value: text.slice(index, end < 0 ? undefined : end + 2),
      });
      index = end < 0 ? text.length : end + 2;
      continue;
    }
    if (char === "'" || char === '"' || char === "`") {
      let end = index + 1;
      while (end < text.length) {
        if (text[end] === char) {
          if ((char === "'" || char === '"') && text[end + 1] === char) {
            end += 2;
            continue;
          }
          end += 1;
          break;
        }
        end += 1;
      }
      tokens.push({ type: "string", value: text.slice(index, end) });
      index = end;
      continue;
    }
    if (/[A-Za-z_$\u0080-\uFFFF]/.test(char)) {
      let end = index + 1;
      while (end < text.length && /[\w$\u0080-\uFFFF]/.test(text[end]!)) end += 1;
      tokens.push({ type: "word", value: text.slice(index, end) });
      index = end;
      continue;
    }
    if (/\d/.test(char)) {
      let end = index + 1;
      while (end < text.length && /[\d.]/.test(text[end]!)) end += 1;
      tokens.push({ type: "string", value: text.slice(index, end) });
      index = end;
      continue;
    }
    const pair = text.slice(index, index + 2);
    if (["<=", ">=", "<>", "!=", "||", "&&", "::", ":=", "->"].includes(pair)) {
      tokens.push({ type: "punct", value: pair });
      index += 2;
      continue;
    }
    tokens.push({ type: "punct", value: char });
    index += 1;
  }
  return tokens;
}

export function formatSql(text: string): string {
  const tokens = tokenizeSql(text);
  let output = "";
  let previousWord = "";
  const writeSpace = () => {
    if (output && !/[\s(.]$/.test(output)) output += " ";
  };
  const writeNewline = () => {
    output = output.replace(/[ \t]+$/, "");
    if (output && !output.endsWith("\n")) output += "\n";
  };
  for (const token of tokens) {
    if (token.type === "word") {
      const upper = token.value.toUpperCase();
      const keyword = SQL_KEYWORDS.has(upper.toLowerCase());
      const value = keyword ? upper : token.value;
      if (
        SQL_BREAK_BEFORE.has(upper.toLowerCase()) &&
        output.trim() &&
        !(upper === "FROM" && previousWord === "DELETE")
      ) {
        writeNewline();
      }
      writeSpace();
      output += value;
      previousWord = upper;
      continue;
    }
    if (token.type === "string") {
      writeSpace();
      output += token.value;
      previousWord = "";
      continue;
    }
    if (token.type === "comment") {
      writeSpace();
      output += token.value;
      if (token.value.startsWith("--")) writeNewline();
      continue;
    }
    switch (token.value) {
      case ",":
        output = output.replace(/[ \t]+$/, "");
        output += ", ";
        previousWord = "";
        break;
      case ".":
        output = output.replace(/[ \t]+$/, "");
        output += ".";
        previousWord = "";
        break;
      case "(":
        writeSpace();
        output += "(";
        previousWord = "";
        break;
      case ")":
      case "]":
        output = output.replace(/[ \t]+$/, "");
        output += token.value;
        previousWord = "";
        break;
      case "[":
        writeSpace();
        output += "[";
        previousWord = "";
        break;
      case ";":
        output = output.replace(/[ \t]+$/, "");
        output += ";";
        writeNewline();
        previousWord = "";
        break;
      case "::":
      case ":=":
        output = output.replace(/[ \t]+$/, "");
        output += token.value;
        previousWord = "";
        break;
      case "*":
        writeSpace();
        output += "*";
        previousWord = "";
        break;
      default:
        writeSpace();
        output += token.value;
        output += " ";
        previousWord = "";
    }
  }
  return output.trimEnd();
}
