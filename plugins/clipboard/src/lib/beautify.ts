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
markdown.renderer.rules.link_open = (tokens, index, options, _env, self) => {
  const token = tokens[index];
  if (token.attrIndex("target") < 0) token.attrPush(["target", "_blank"]);
  if (token.attrIndex("rel") < 0) token.attrPush(["rel", "noreferrer noopener"]);
  return self.renderToken(tokens, index, options);
};

export function formatLabel(format: TextFormat): string {
  return FORMAT_LABELS[format];
}

export function detectTextFormat(text: string): TextFormat | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (isJson(trimmed)) return "json";
  if (isXml(trimmed)) return "xml";
  if (isSql(trimmed)) return "sql";
  if (isYaml(trimmed)) return "yaml";
  if (isMarkdown(trimmed)) return "markdown";
  return null;
}

export function beautifyText(text: string, format: TextFormat): BeautifiedText | null {
  try {
    switch (format) {
      case "markdown":
        return { html: markdown.render(text) };
      case "json":
        return isJson(text.trim()) ? { code: JSON.stringify(JSON.parse(text), null, 2) } : null;
      case "xml":
        return { code: formatXml(text) };
      case "sql":
        return { code: formatSql(text) };
      case "yaml": {
        const doc = parseDocument(text);
        if (doc.errors.length) return null;
        const code = doc.toString({ indent: 2 });
        return code.trim() ? { code } : null;
      }
    }
  } catch {
    return null;
  }
}

function isJson(text: string): boolean {
  if (!text.startsWith("{") && !text.startsWith("[")) return false;
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" && value !== null;
  } catch {
    return false;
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

function isYaml(text: string): boolean {
  const doc = parseDocument(text);
  if (doc.errors.length) return false;
  const contents = doc.contents;
  if (isMap(contents)) return text.includes("\n") || text.startsWith("---");
  if (isSeq(contents))
    return text.startsWith("---") || contents.items.some((item: unknown) => isMap(item));
  return false;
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
