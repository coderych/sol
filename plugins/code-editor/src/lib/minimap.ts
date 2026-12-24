export type MinimapTokenKind =
  | "plain"
  | "keyword"
  | "string"
  | "comment"
  | "number"
  | "heading"
  | "key";

export interface MinimapToken {
  col: number;
  len: number;
  kind: MinimapTokenKind;
}

export interface MinimapMetricsInput {
  lineCount: number;
  canvasHeight: number;
  viewportHeight: number;
  scrollTop: number;
  scrollHeight: number;
  /** 编辑器当前可见区顶部对应的逻辑行（1-based 浮点，1.0 为第 1 行顶部） */
  firstVisibleLine?: number;
  /** 编辑器当前可见区底部对应的逻辑行（1-based 浮点，lineCount + 1 为末行底部） */
  lastVisibleLine?: number;
  linePitch?: number;
  paddingTop?: number;
  paddingBottom?: number;
}

export interface MinimapMetrics {
  linePitch: number;
  paddingTop: number;
  contentHeight: number;
  visibleMapHeight: number;
  mapScrollTop: number;
  scrollRatio: number;
  sliderTop: number;
  sliderHeight: number;
  sliderTravel: number;
  maxEditorScroll: number;
  startLine: number;
  endLine: number;
}

export interface PreviewSnippetLine {
  number: number;
  text: string;
  isTarget: boolean;
}

export interface HighlightSegment {
  text: string;
  cls: string;
}

export const MINIMAP_LINE_PITCH = 3;
export const MINIMAP_LINE_HEIGHT = 2;
export const MINIMAP_MAX_COLS = 96;

const KEYWORD_SET = new Set([
  "abstract",
  "as",
  "async",
  "await",
  "break",
  "case",
  "catch",
  "class",
  "const",
  "continue",
  "crate",
  "def",
  "default",
  "delete",
  "do",
  "elif",
  "else",
  "enum",
  "export",
  "extends",
  "false",
  "finally",
  "fn",
  "for",
  "from",
  "func",
  "function",
  "if",
  "impl",
  "import",
  "in",
  "interface",
  "is",
  "let",
  "loop",
  "match",
  "mod",
  "mut",
  "new",
  "null",
  "package",
  "private",
  "protected",
  "pub",
  "public",
  "return",
  "select",
  "self",
  "static",
  "struct",
  "super",
  "switch",
  "this",
  "throw",
  "trait",
  "true",
  "try",
  "type",
  "typeof",
  "undefined",
  "use",
  "var",
  "void",
  "where",
  "while",
  "with",
  "yield",
]);

const HASH_COMMENT_LANGS = new Set([
  "python",
  "shell",
  "bash",
  "yaml",
  "toml",
  "ini",
  "ruby",
  "dockerfile",
  "perl",
  "r",
]);

function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

export function computeMinimapMetrics(input: MinimapMetricsInput): MinimapMetrics {
  const linePitch = input.linePitch ?? MINIMAP_LINE_PITCH;
  const paddingTop = input.paddingTop ?? 0;
  const paddingBottom = input.paddingBottom ?? 0;
  const lineCount = Math.max(1, input.lineCount);
  const contentHeight = lineCount * linePitch;
  const availHeight = Math.max(0, input.canvasHeight - paddingTop - paddingBottom);
  const maxEditorScroll = Math.max(0, input.scrollHeight - input.viewportHeight);
  const pixelScrollRatio = maxEditorScroll > 0 ? clamp(input.scrollTop / maxEditorScroll, 0, 1) : 0;

  const maxMapScroll = Math.max(0, contentHeight - availHeight);
  const visibleMapHeight = Math.min(contentHeight, availHeight);

  const hasVisibleLines =
    typeof input.firstVisibleLine === "number" &&
    typeof input.lastVisibleLine === "number" &&
    Number.isFinite(input.firstVisibleLine) &&
    Number.isFinite(input.lastVisibleLine);

  let scrollRatio = pixelScrollRatio;
  let sliderHeight: number;
  let sliderTravel: number;
  let sliderTop: number;
  let mapScrollTop: number;

  if (hasVisibleLines) {
    const first = clamp(input.firstVisibleLine!, 1, lineCount + 1);
    const last = clamp(input.lastVisibleLine!, first, lineCount + 1);
    const visibleLines = Math.max(0, last - first);
    const rawSliderHeight = visibleLines * linePitch;
    sliderHeight =
      maxEditorScroll > 0
        ? Math.min(visibleMapHeight, Math.max(22, rawSliderHeight))
        : visibleMapHeight;
    sliderTravel = Math.max(0, visibleMapHeight - sliderHeight);

    const scrollableLines = lineCount - visibleLines;
    scrollRatio =
      maxEditorScroll <= 0
        ? 0
        : scrollableLines > 0.001
          ? clamp((first - 1) / scrollableLines, 0, 1)
          : pixelScrollRatio;

    const extraSlider = Math.max(0, sliderHeight - rawSliderHeight);
    if (maxMapScroll <= 0) {
      mapScrollTop = 0;
      const alignedOffset = (first - 1) * linePitch - extraSlider * scrollRatio;
      sliderTop = paddingTop + clamp(alignedOffset, 0, sliderTravel);
    } else {
      sliderTop = paddingTop + scrollRatio * sliderTravel;
      mapScrollTop = clamp(
        (first - 1) * linePitch - (sliderTop - paddingTop) - extraSlider * scrollRatio,
        0,
        maxMapScroll,
      );
    }
  } else {
    mapScrollTop = scrollRatio * maxMapScroll;
    const visibleFraction =
      input.scrollHeight > 0 ? clamp(input.viewportHeight / input.scrollHeight, 0, 1) : 1;
    const rawSliderHeight =
      maxEditorScroll > 0 ? Math.max(22, visibleFraction * contentHeight) : visibleMapHeight;
    sliderHeight = Math.min(visibleMapHeight, rawSliderHeight);
    sliderTravel = Math.max(0, visibleMapHeight - sliderHeight);
    sliderTop = paddingTop + scrollRatio * sliderTravel;
  }

  const startLine = Math.max(1, Math.floor(mapScrollTop / linePitch) + 1);
  const endLine = Math.min(
    lineCount,
    Math.ceil((mapScrollTop + availHeight + linePitch) / linePitch),
  );

  return {
    linePitch,
    paddingTop,
    contentHeight,
    visibleMapHeight,
    mapScrollTop,
    scrollRatio,
    sliderTop,
    sliderHeight,
    sliderTravel,
    maxEditorScroll,
    startLine,
    endLine,
  };
}

export function yToMinimapLine(y: number, metrics: MinimapMetrics, lineCount: number): number {
  const docY = y - metrics.paddingTop + metrics.mapScrollTop;
  const raw = Math.floor(docY / metrics.linePitch) + 1;
  return clamp(raw, 1, Math.max(1, lineCount));
}

export function yToEditorScrollTop(y: number, metrics: MinimapMetrics, anchorRatio = 0.5): number {
  if (metrics.maxEditorScroll <= 0 || metrics.sliderTravel <= 0) return 0;
  const targetSliderTop = y - metrics.sliderHeight * anchorRatio;
  const ratio = clamp((targetSliderTop - metrics.paddingTop) / metrics.sliderTravel, 0, 1);
  return ratio * metrics.maxEditorScroll;
}

export function tokenizeMinimapLine(line: string, languageId: string, tabSize = 2): MinimapToken[] {
  if (!line) return [];
  const tokens: MinimapToken[] = [];
  const maxCols = MINIMAP_MAX_COLS;

  // Quick markdown heading check
  if (languageId === "markdown" && /^\s*#{1,6}\s+/.test(line)) {
    const trimmed = line.trimStart();
    const indent = line.length - trimmed.length;
    const len = Math.min(trimmed.length, Math.max(0, maxCols - indent));
    if (len > 0) tokens.push({ col: indent, len, kind: "heading" });
    return tokens;
  }

  let col = 0;
  let i = 0;
  const n = line.length;
  const supportsHashComment = HASH_COMMENT_LANGS.has(languageId);
  const supportsSqlComment = languageId === "sql";

  while (i < n && col < maxCols) {
    const ch = line[i]!;

    // Whitespace
    if (ch === " ") {
      col += 1;
      i += 1;
      continue;
    }
    if (ch === "\t") {
      const step = tabSize - (col % tabSize);
      col += step;
      i += 1;
      continue;
    }

    // Line comments
    if (
      (ch === "/" && line[i + 1] === "/") ||
      (ch === "/" && line[i + 1] === "*") ||
      (ch === "*" && i === line.length - line.trimStart().length && line[i + 1] === " ") ||
      (supportsHashComment && ch === "#") ||
      (supportsSqlComment && ch === "-" && line[i + 1] === "-")
    ) {
      const rem = Math.min(n - i, maxCols - col);
      if (rem > 0) tokens.push({ col, len: rem, kind: "comment" });
      break;
    }

    // Strings & JSON keys
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      const startCol = col;
      let j = i + 1;
      while (j < n && col + (j - i) < maxCols) {
        if (line[j] === "\\" && j + 1 < n) {
          j += 2;
          continue;
        }
        if (line[j] === quote) {
          j += 1;
          break;
        }
        j += 1;
      }
      const len = Math.min(j - i, maxCols - startCol);
      let kind: MinimapTokenKind = "string";
      if (languageId === "json" && quote === '"') {
        let k = j;
        while (k < n && (line[k] === " " || line[k] === "\t")) k += 1;
        if (line[k] === ":") kind = "key";
      }
      if (len > 0) tokens.push({ col: startCol, len, kind });
      col += len;
      i = j;
      continue;
    }

    // Numbers
    if (ch >= "0" && ch <= "9") {
      const startCol = col;
      let j = i + 1;
      while (j < n && /[0-9a-fA-FxXoObB._]/.test(line[j]!)) j += 1;
      const len = Math.min(j - i, maxCols - startCol);
      if (len > 0) tokens.push({ col: startCol, len, kind: "number" });
      col += len;
      i = j;
      continue;
    }

    // Identifiers / keywords
    if (/[A-Za-z_$]/.test(ch)) {
      const startCol = col;
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_$-]/.test(line[j]!)) j += 1;
      const word = line.slice(i, j);
      const len = Math.min(j - i, maxCols - startCol);
      let kind: MinimapTokenKind = KEYWORD_SET.has(word.toLowerCase()) ? "keyword" : "plain";
      if (languageId === "yaml" && line[j] === ":") kind = "key";
      if (len > 0) tokens.push({ col: startCol, len, kind });
      col += len;
      i = j;
      continue;
    }

    // Symbols / punctuation run
    const startCol = col;
    let j = i + 1;
    while (
      j < n &&
      col + (j - i) < maxCols &&
      !/[\s"'`A-Za-z0-9_$]/.test(line[j]!) &&
      !(line[j] === "/" && (line[j + 1] === "/" || line[j + 1] === "*"))
    ) {
      j += 1;
    }
    const len = Math.min(j - i, maxCols - startCol);
    if (len > 0) tokens.push({ col: startCol, len, kind: "plain" });
    col += len;
    i = j;
  }

  return tokens;
}

export function highlightPreviewLine(line: string, languageId: string): HighlightSegment[] {
  if (!line) return [{ text: " ", cls: "" }];
  if (languageId === "markdown" && /^\s*#{1,6}\s+/.test(line)) {
    return [{ text: line, cls: "cm-tok-heading" }];
  }

  const segments: HighlightSegment[] = [];
  const push = (text: string, cls: string) => {
    if (!text) return;
    const prev = segments[segments.length - 1];
    if (prev && prev.cls === cls) prev.text += text;
    else segments.push({ text, cls });
  };

  let i = 0;
  const n = line.length;
  const supportsHashComment = HASH_COMMENT_LANGS.has(languageId);
  const supportsSqlComment = languageId === "sql";

  while (i < n) {
    const ch = line[i]!;

    if (ch === " " || ch === "\t") {
      let j = i + 1;
      while (j < n && (line[j] === " " || line[j] === "\t")) j += 1;
      push(line.slice(i, j), "");
      i = j;
      continue;
    }

    if (
      (ch === "/" && line[i + 1] === "/") ||
      (ch === "/" && line[i + 1] === "*") ||
      (ch === "*" && i === line.length - line.trimStart().length && line[i + 1] === " ") ||
      (supportsHashComment && ch === "#") ||
      (supportsSqlComment && ch === "-" && line[i + 1] === "-")
    ) {
      push(line.slice(i), "cm-tok-comment");
      break;
    }

    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      let j = i + 1;
      while (j < n) {
        if (line[j] === "\\" && j + 1 < n) {
          j += 2;
          continue;
        }
        if (line[j] === quote) {
          j += 1;
          break;
        }
        j += 1;
      }
      let cls = "cm-tok-string";
      if ((languageId === "json" || languageId === "yaml") && (quote === '"' || quote === "'")) {
        let k = j;
        while (k < n && (line[k] === " " || line[k] === "\t")) k += 1;
        if (line[k] === ":") cls = "cm-tok-attr";
      }
      push(line.slice(i, j), cls);
      i = j;
      continue;
    }

    if (ch >= "0" && ch <= "9") {
      let j = i + 1;
      while (j < n && /[0-9a-fA-FxXoObB._]/.test(line[j]!)) j += 1;
      push(line.slice(i, j), "cm-tok-number");
      i = j;
      continue;
    }

    if (/[A-Za-z_$]/.test(ch)) {
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_$-]/.test(line[j]!)) j += 1;
      const word = line.slice(i, j);
      const lower = word.toLowerCase();
      let cls = "";
      if (lower === "true" || lower === "false" || lower === "null" || lower === "undefined") {
        cls = "cm-tok-literal";
      } else if (KEYWORD_SET.has(lower)) {
        cls = "cm-tok-keyword";
      } else if (
        (languageId === "yaml" || languageId === "css" || languageId === "scss") &&
        line[j] === ":"
      ) {
        cls = "cm-tok-attr";
      } else if (line[j] === "(") {
        cls = "cm-tok-func";
      }
      push(word, cls);
      i = j;
      continue;
    }

    let j = i + 1;
    while (
      j < n &&
      !/[\s"'`A-Za-z0-9_$]/.test(line[j]!) &&
      !(line[j] === "/" && (line[j + 1] === "/" || line[j + 1] === "*"))
    ) {
      j += 1;
    }
    push(line.slice(i, j), "cm-tok-op");
    i = j;
  }

  return segments.length ? segments : [{ text: " ", cls: "" }];
}

export function getPreviewSnippet(
  lines: readonly string[],
  centerLine: number,
  radius = 3,
): PreviewSnippetLine[] {
  const total = lines.length;
  if (total === 0) return [];
  const target = clamp(centerLine, 1, total);
  const windowSize = radius * 2 + 1;
  let start = Math.max(1, target - radius);
  let end = Math.min(total, start + windowSize - 1);
  start = Math.max(1, end - windowSize + 1);

  const out: PreviewSnippetLine[] = [];
  for (let num = start; num <= end; num += 1) {
    out.push({
      number: num,
      text: lines[num - 1] ?? "",
      isTarget: num === target,
    });
  }
  return out;
}
