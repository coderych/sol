export type OutlineSymbolKind =
  | "heading"
  | "function"
  | "class"
  | "interface"
  | "struct"
  | "key"
  | "section"
  | "tag";

export interface OutlineSymbol {
  name: string;
  kind: OutlineSymbolKind;
  line: number;
  depth: number;
  detail?: string;
}

const MAX_SYMBOLS = 250;

function extractMarkdownOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  let inFence = false;
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    if (/^\s*(?:```|~~~)/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    const match = /^(#{1,6})\s+(.+?)\s*#*\s*$/.exec(line);
    if (match) {
      result.push({
        name: match[2]!,
        kind: "heading",
        line: i + 1,
        depth: match[1]!.length - 1,
        detail: `H${match[1]!.length}`,
      });
    }
  }
  return result;
}

function extractJsonOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    const match = /^(\s*)"([^"\\]+)"\s*:\s*(.*)$/.exec(line);
    if (!match) continue;
    const indent = match[1]!.replace(/\t/g, "  ").length;
    const depth = Math.floor(indent / 2);
    // 仅展示前 3 层键，避免超长 JSON 淹没大纲
    if (depth > 3) continue;
    const rawValue = match[3]!.trim();
    const detail = rawValue.startsWith("{")
      ? "{}"
      : rawValue.startsWith("[")
        ? "[]"
        : rawValue.replace(/,\s*$/, "").slice(0, 24);
    result.push({
      name: match[2]!,
      kind: "key",
      line: i + 1,
      depth: Math.max(0, depth - 1),
      detail,
    });
  }
  return result;
}

function extractJsTsOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("*")) continue;

    // Vue SFC blocks
    const sfc = /^<(template|script|style)\b/.exec(trimmed);
    if (sfc) {
      result.push({ name: `<${sfc[1]!}>`, kind: "tag", line: i + 1, depth: 0 });
      continue;
    }

    const indent = line.length - line.trimStart().length;
    const depth = indent >= 2 ? 1 : 0;

    let match: RegExpExecArray | null;
    if ((match = /^(?:export\s+)?(?:default\s+)?(?:abstract\s+)?class\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "class", line: i + 1, depth, detail: "class" });
    } else if ((match = /^(?:export\s+)?interface\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "interface", line: i + 1, depth, detail: "interface" });
    } else if ((match = /^(?:export\s+)?type\s+(\w+)\s*=/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "interface", line: i + 1, depth, detail: "type" });
    } else if ((match = /^(?:export\s+)?enum\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "struct", line: i + 1, depth, detail: "enum" });
    } else if (
      (match = /^(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*(\w+)\s*\(/.exec(
        trimmed,
      ))
    ) {
      result.push({ name: match[1]!, kind: "function", line: i + 1, depth, detail: "fn" });
    } else if (
      (match = /^(?:export\s+)?const\s+(\w+)\s*=\s*(?:async\s*)?(?:\([^)]*\)|\w+)\s*=>/.exec(
        trimmed,
      ))
    ) {
      result.push({ name: match[1]!, kind: "function", line: i + 1, depth, detail: "fn" });
    }
  }
  return result;
}

function extractRustOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    const trimmed = line.trim();
    const depth = line.length - line.trimStart().length >= 4 ? 1 : 0;
    let match: RegExpExecArray | null;
    if ((match = /^(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "section", line: i + 1, depth, detail: "mod" });
    } else if ((match = /^(?:pub(?:\([^)]*\))?\s+)?struct\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "struct", line: i + 1, depth, detail: "struct" });
    } else if ((match = /^(?:pub(?:\([^)]*\))?\s+)?enum\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "struct", line: i + 1, depth, detail: "enum" });
    } else if ((match = /^(?:pub(?:\([^)]*\))?\s+)?trait\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "interface", line: i + 1, depth, detail: "trait" });
    } else if ((match = /^impl(?:<[^>]+>)?\s+([^{]+)/.exec(trimmed))) {
      result.push({
        name: match[1]!.trim().slice(0, 36),
        kind: "class",
        line: i + 1,
        depth: 0,
        detail: "impl",
      });
    } else if (
      (match = /^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)/.exec(trimmed))
    ) {
      result.push({ name: match[1]!, kind: "function", line: i + 1, depth, detail: "fn" });
    }
  }
  return result;
}

function extractPythonOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    const trimmed = line.trim();
    const depth = Math.min(2, Math.floor((line.length - line.trimStart().length) / 4));
    let match: RegExpExecArray | null;
    if ((match = /^class\s+(\w+)/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "class", line: i + 1, depth, detail: "class" });
    } else if ((match = /^(?:async\s+)?def\s+(\w+)\s*\(/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "function", line: i + 1, depth, detail: "def" });
    }
  }
  return result;
}

function extractGoOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const trimmed = lines[i]!.trim();
    let match: RegExpExecArray | null;
    if ((match = /^type\s+(\w+)\s+(struct|interface)\b/.exec(trimmed))) {
      result.push({
        name: match[1]!,
        kind: match[2] === "interface" ? "interface" : "struct",
        line: i + 1,
        depth: 0,
        detail: match[2],
      });
    } else if ((match = /^func\s+(?:\([^)]+\)\s*)?(\w+)\s*\(/.exec(trimmed))) {
      result.push({ name: match[1]!, kind: "function", line: i + 1, depth: 0, detail: "func" });
    }
  }
  return result;
}

function extractCssOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    if (line.startsWith(" ") || line.startsWith("\t")) continue;
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("/*") || trimmed.startsWith("*")) continue;
    const match = /^([.#@:a-zA-Z][^{]+?)\s*\{/.exec(trimmed);
    if (match) {
      result.push({
        name: match[1]!.trim().slice(0, 44),
        kind: trimmed.startsWith("@") ? "section" : "key",
        line: i + 1,
        depth: 0,
      });
    }
  }
  return result;
}

function extractConfigOutline(lines: string[], isToml: boolean): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const line = lines[i]!;
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    if (isToml) {
      const sec = /^\[+([^\]]+)\]+/.exec(trimmed);
      if (sec) {
        result.push({ name: sec[1]!.trim(), kind: "section", line: i + 1, depth: 0 });
      }
      continue;
    }
    const match = /^(\s*)([A-Za-z0-9_.-]+)\s*:/.exec(line);
    if (match) {
      const depth = Math.floor(match[1]!.length / 2);
      if (depth <= 1) {
        result.push({ name: match[2]!, kind: "key", line: i + 1, depth });
      }
    }
  }
  return result;
}

function extractSqlOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const trimmed = lines[i]!.trim();
    const match =
      /^CREATE\s+(?:OR\s+REPLACE\s+)?(TABLE|VIEW|INDEX|FUNCTION|TRIGGER)\s+(?:IF\s+NOT\s+EXISTS\s+)?([^\s(]+)/i.exec(
        trimmed,
      );
    if (match) {
      result.push({
        name: match[2]!,
        kind: "section",
        line: i + 1,
        depth: 0,
        detail: match[1]!.toUpperCase(),
      });
    }
  }
  return result;
}

function extractGenericOutline(lines: string[]): OutlineSymbol[] {
  const result: OutlineSymbol[] = [];
  for (let i = 0; i < lines.length && result.length < MAX_SYMBOLS; i += 1) {
    const trimmed = lines[i]!.trim();
    const heading = /^(#{1,6})\s+(.+)/.exec(trimmed);
    if (heading) {
      result.push({
        name: heading[2]!.trim(),
        kind: "heading",
        line: i + 1,
        depth: heading[1]!.length - 1,
      });
      continue;
    }
    const fn =
      /^(?:public|private|protected|static|async|func|function|def|fn|class|struct|interface)\s+(\w+)/.exec(
        trimmed,
      );
    if (fn) {
      result.push({ name: fn[1]!, kind: "function", line: i + 1, depth: 0 });
    }
  }
  return result;
}

export function extractOutline(text: string, languageId: string): OutlineSymbol[] {
  if (!text.trim()) return [];
  const lines = text.split(/\r?\n/);
  switch (languageId) {
    case "markdown":
      return extractMarkdownOutline(lines);
    case "json":
      return extractJsonOutline(lines);
    case "typescript":
    case "tsx":
    case "javascript":
    case "jsx":
    case "vue":
      return extractJsTsOutline(lines);
    case "rust":
      return extractRustOutline(lines);
    case "python":
      return extractPythonOutline(lines);
    case "go":
      return extractGoOutline(lines);
    case "css":
    case "scss":
      return extractCssOutline(lines);
    case "toml":
    case "ini":
      return extractConfigOutline(lines, true);
    case "yaml":
      return extractConfigOutline(lines, false);
    case "sql":
      return extractSqlOutline(lines);
    default:
      return extractGenericOutline(lines);
  }
}

export function findActiveSymbolIndex(symbols: OutlineSymbol[], currentLine: number): number {
  let active = -1;
  for (let i = 0; i < symbols.length; i += 1) {
    if (symbols[i]!.line <= currentLine) active = i;
    else break;
  }
  return active;
}
