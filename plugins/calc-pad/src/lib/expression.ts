/** 面向计算稿纸的安全表达式与多行求值引擎（不执行 eval）。 */

export interface EvalSuccess {
  ok: true;
  value: number;
}

export interface EvalFailure {
  ok: false;
  error: string;
}

export type EvalResult = EvalSuccess | EvalFailure;

export interface EvalEnvironment {
  variables?: ReadonlyMap<string, number>;
  lastValue?: number | null;
  lineValues?: ReadonlyMap<number, number>;
  blockValues?: readonly number[];
  allValues?: readonly number[];
}

export type SheetLineKind = "blank" | "comment" | "text" | "value" | "error";

export interface SheetLineResult {
  lineNumber: number;
  source: string;
  kind: SheetLineKind;
  value?: number;
  text: string;
  raw: string;
  rmb: string;
  error: string;
  variableName?: string;
  isSummary?: boolean;
}

export interface SheetEvalResult {
  lines: SheetLineResult[];
  total: number | null;
  totalText: string;
  totalRaw: string;
  validCount: number;
}

const FULL_WIDTH: Record<string, string> = {
  "（": "(",
  "）": ")",
  "＋": "+",
  "－": "-",
  "×": "*",
  "÷": "/",
  "＊": "*",
  "／": "/",
  "。": ".",
  "＝": "=",
  "％": "%",
  "，": ",",
  "：": ":",
  "；": ";",
};

const CHINESE_UNITS: Record<string, number> = {
  百: 1e2,
  千: 1e3,
  万: 1e4,
  亿: 1e8,
};

const SUMMARY_SUM_KEYWORDS = new Set(["sum", "total", "合计", "总计", "小计", "求和"]);
const SUMMARY_AVG_KEYWORDS = new Set(["avg", "average", "mean", "平均", "均值", "平均值"]);
const SUMMARY_COUNT_KEYWORDS = new Set(["count", "计数", "个数"]);
const PREV_KEYWORDS = new Set(["ans", "prev", "上行", "上一行"]);

const BUILTIN_CONSTANTS: Record<string, number> = {
  pi: Math.PI,
  π: Math.PI,
  e: Math.E,
};

const BUILTIN_FUNCTIONS: Record<string, (...args: number[]) => number> = {
  sqrt: (x) => {
    if (x < 0) throw new EvalError("负数不能开平方");
    return Math.sqrt(x);
  },
  abs: (x) => Math.abs(x),
  round: (x, digits = 0) => {
    const factor = 10 ** Math.trunc(digits);
    return Math.round(x * factor) / factor;
  },
  floor: (x) => Math.floor(x),
  ceil: (x) => Math.ceil(x),
  trunc: (x) => Math.trunc(x),
  pow: (x, y) => x ** y,
  log: (x, base) => {
    if (x <= 0) throw new EvalError("对数参数必须大于 0");
    if (base === undefined) return Math.log10(x);
    if (base <= 0 || base === 1) throw new EvalError("对数底数无效");
    return Math.log(x) / Math.log(base);
  },
  log10: (x) => {
    if (x <= 0) throw new EvalError("对数参数必须大于 0");
    return Math.log10(x);
  },
  log2: (x) => {
    if (x <= 0) throw new EvalError("对数参数必须大于 0");
    return Math.log2(x);
  },
  ln: (x) => {
    if (x <= 0) throw new EvalError("对数参数必须大于 0");
    return Math.log(x);
  },
  exp: (x) => Math.exp(x),
  sin: (x) => Math.sin(x),
  cos: (x) => Math.cos(x),
  tan: (x) => Math.tan(x),
  asin: (x) => Math.asin(x),
  acos: (x) => Math.acos(x),
  atan: (x) => Math.atan(x),
  max: (...args) => {
    if (!args.length) throw new EvalError("max 至少需要一个参数");
    return Math.max(...args);
  },
  min: (...args) => {
    if (!args.length) throw new EvalError("min 至少需要一个参数");
    return Math.min(...args);
  },
  sum: (...args) => args.reduce((acc, item) => acc + item, 0),
  avg: (...args) => {
    if (!args.length) throw new EvalError("avg 至少需要一个参数");
    return args.reduce((acc, item) => acc + item, 0) / args.length;
  },
  mean: (...args) => {
    if (!args.length) throw new EvalError("mean 至少需要一个参数");
    return args.reduce((acc, item) => acc + item, 0) / args.length;
  },
};

export function normalizeExpression(text: string): string {
  return text
    .replace(/[（）＋－×÷＊／。＝％，：；]/g, (char) => FULL_WIDTH[char] ?? char)
    .replace(/([\d)%])\s*[xX]\s*(?=[\d(])/g, "$1*");
}

function cleanFloat(value: number): number {
  if (!Number.isFinite(value)) return value;
  if (Math.abs(value) < 1e-12) return 0;
  if (Math.abs(value) < 1e15) {
    return Number(value.toPrecision(12));
  }
  return value;
}

function isIdentStart(char: string | undefined): boolean {
  if (!char) return false;
  return /^[\p{L}_$π]$/u.test(char);
}

function isIdentContinue(char: string | undefined): boolean {
  if (!char) return false;
  return /^[\p{L}\p{N}_$π]$/u.test(char);
}

function isDigit(char: string | undefined): boolean {
  return char !== undefined && char >= "0" && char <= "9";
}

function resolveAggregate(keyword: string, env?: EvalEnvironment): number | null {
  const lower = keyword.toLowerCase();
  const block = env?.blockValues && env.blockValues.length > 0 ? env.blockValues : env?.allValues;
  if (SUMMARY_SUM_KEYWORDS.has(lower)) {
    return (block ?? []).reduce((acc, n) => acc + n, 0);
  }
  if (SUMMARY_AVG_KEYWORDS.has(lower)) {
    if (!block || block.length === 0) return 0;
    return block.reduce((acc, n) => acc + n, 0) / block.length;
  }
  if (SUMMARY_COUNT_KEYWORDS.has(lower)) {
    return block?.length ?? 0;
  }
  return null;
}

class EvalError extends Error {}

export function evaluate(expression: string, env?: EvalEnvironment): EvalResult {
  const text = normalizeExpression(expression).trim();
  if (!text) return { ok: false, error: "请输入表达式" };
  let index = 0;
  let functionArgDepth = 0;

  function skip(): void {
    while (index < text.length && /\s/.test(text[index]!)) index++;
  }

  function peekNextNonSpace(from = index): string | undefined {
    let cursor = from;
    while (cursor < text.length && /\s/.test(text[cursor]!)) cursor++;
    return text[cursor];
  }

  interface TermValue {
    value: number;
    isPercent: boolean;
  }

  function parseExpression(): number {
    let value = parseTerm().value;
    for (;;) {
      skip();
      const operator = text[index];
      if (operator !== "+" && operator !== "-") return value;
      index++;
      const right = parseTerm();
      if (right.isPercent) {
        value = operator === "+" ? value * (1 + right.value) : value * (1 - right.value);
      } else {
        value = operator === "+" ? value + right.value : value - right.value;
      }
    }
  }

  function parseTerm(): TermValue {
    let left = parseUnary();
    let combined = false;
    for (;;) {
      skip();
      const operator = text[index];
      if (operator === "*" || operator === "/") {
        index++;
        const right = parseUnary();
        if (operator === "/") {
          if (right.value === 0) throw new EvalError("除数不能为 0");
          left = { value: left.value / right.value, isPercent: false };
        } else {
          left = { value: left.value * right.value, isPercent: false };
        }
        combined = true;
        continue;
      }
      // `%` 作为取模运算：仅当后面紧跟可作为操作数的起始符号时生效（如 10 % 3）
      if (operator === "%") {
        const after = peekNextNonSpace(index + 1);
        if (
          after !== undefined &&
          (isDigit(after) || after === "." || after === "(" || isIdentStart(after))
        ) {
          index++;
          const right = parseUnary();
          if (right.value === 0) throw new EvalError("除数不能为 0");
          left = { value: left.value % right.value, isPercent: false };
          combined = true;
          continue;
        }
      }
      // 隐式乘法：2(3+4)、(1+2)(3+4)、2pi、2sqrt(9)
      if (operator === "(" || isIdentStart(operator)) {
        const right = parseUnary();
        left = { value: left.value * right.value, isPercent: false };
        combined = true;
        continue;
      }
      return combined ? { value: left.value, isPercent: false } : left;
    }
  }

  function parseUnary(): TermValue {
    skip();
    const char = text[index];
    if (char === "+" || char === "-") {
      index++;
      const operand = parseUnary();
      return {
        value: char === "-" ? -operand.value : operand.value,
        isPercent: operand.isPercent,
      };
    }
    return parsePower();
  }

  function parsePower(): TermValue {
    const base = parsePostfix();
    skip();
    if (text[index] === "^" || text.slice(index, index + 2) === "**") {
      index += text[index] === "^" ? 1 : 2;
      const exponent = parseUnary();
      return { value: base.value ** exponent.value, isPercent: false };
    }
    return base;
  }

  function parsePostfix(): TermValue {
    let value = parsePrimary();
    let isPercent = false;
    for (;;) {
      skip();
      const char = text[index];
      if (char === "%") {
        // 如果 `%` 后面紧跟操作数，则留给 parseTerm 作为取模运算
        const after = peekNextNonSpace(index + 1);
        if (
          after !== undefined &&
          (isDigit(after) || after === "." || after === "(" || isIdentStart(after))
        ) {
          break;
        }
        index++;
        value /= 100;
        isPercent = true;
        continue;
      }
      break;
    }
    return { value, isPercent };
  }

  function parsePrimary(): number {
    skip();
    const char = text[index];
    if (char === "(") {
      index++;
      const value = parseExpression();
      skip();
      if (text[index] !== ")") throw new EvalError("缺少右括号 )");
      index++;
      return value;
    }

    // 数字字面量（在非函数参数上下文中支持千分位如 1,234.56，以及中文数量单位如 1.5万）
    if (isDigit(char) || (char === "." && isDigit(text[index + 1]))) {
      let rawNum = "";
      if (functionArgDepth === 0) {
        const grouped = /^\d{1,3}(?:,\d{3})+(?:\.\d+)?/.exec(text.slice(index));
        if (grouped) {
          rawNum = grouped[0].replace(/,/g, "");
          index += grouped[0].length;
        }
      }
      if (!rawNum) {
        const plain = /^\d*\.?\d+(?:[eE][+-]?\d+)?/.exec(text.slice(index));
        if (!plain) throw new EvalError(`第 ${index + 1} 个字符无法识别「${char}」`);
        rawNum = plain[0];
        index += plain[0].length;
      }
      let value = Number(rawNum);
      if (!Number.isFinite(value)) throw new EvalError("结果超出可计算范围");
      // 中文数量单位后缀：1.5万、2千万、3亿
      while (index < text.length && text[index]! in CHINESE_UNITS) {
        value *= CHINESE_UNITS[text[index]!]!;
        index++;
      }
      return value;
    }

    // 标识符：函数、变量、常量、行引用（_1 / L1）、汇总关键词
    if (isIdentStart(char)) {
      const start = index;
      while (index < text.length && isIdentContinue(text[index])) index++;
      const name = text.slice(start, index);
      const lower = name.toLowerCase();

      skip();
      if (text[index] === "(") {
        const fn = BUILTIN_FUNCTIONS[lower];
        if (!fn) throw new EvalError(`未知函数「${name}」`);
        index++;
        const args: number[] = [];
        functionArgDepth++;
        try {
          skip();
          if (text[index] !== ")") {
            for (;;) {
              args.push(parseExpression());
              skip();
              if (text[index] === ",") {
                index++;
                continue;
              }
              break;
            }
          }
          if (text[index] !== ")") throw new EvalError(`函数 ${name} 缺少右括号 )`);
          index++;
        } finally {
          functionArgDepth--;
        }
        return fn(...args);
      }

      if (env?.variables?.has(name)) {
        return env.variables.get(name)!;
      }
      if (PREV_KEYWORDS.has(lower)) {
        if (env?.lastValue === undefined || env.lastValue === null) {
          throw new EvalError("上一行没有可用结果");
        }
        return env.lastValue;
      }
      const lineRef = /^_(\d+)$/.exec(name);
      if (lineRef && env?.lineValues) {
        const refNum = Number(lineRef[1]);
        const refVal = env.lineValues.get(refNum);
        if (refVal === undefined) throw new EvalError(`第 ${refNum} 行没有可用结果`);
        return refVal;
      }
      const aggregate = resolveAggregate(name, env);
      if (aggregate !== null) return aggregate;
      if (lower in BUILTIN_CONSTANTS) return BUILTIN_CONSTANTS[lower]!;
      throw new EvalError(`未定义变量「${name}」`);
    }

    throw new EvalError(
      char === undefined ? "表达式不完整" : `第 ${index + 1} 个字符无法识别「${char}」`,
    );
  }

  try {
    const value = cleanFloat(parseExpression());
    skip();
    if (index < text.length) {
      throw new EvalError(`第 ${index + 1} 个字符无法识别「${text[index]}」`);
    }
    if (!Number.isFinite(value)) throw new EvalError("结果超出可计算范围");
    return { ok: true, value };
  } catch (error) {
    if (error instanceof EvalError) return { ok: false, error: error.message };
    return { ok: false, error: "表达式无法计算" };
  }
}

/** 剥离行尾 `# ...` 或 `// ...` 注释。 */
export function stripInlineComment(line: string): { code: string; comment: string } {
  const hashIndex = line.indexOf("#");
  const slashIndex = line.indexOf("//");
  let cut = -1;
  if (hashIndex >= 0 && slashIndex >= 0) cut = Math.min(hashIndex, slashIndex);
  else if (hashIndex >= 0) cut = hashIndex;
  else if (slashIndex >= 0) cut = slashIndex;
  if (cut < 0) return { code: line, comment: "" };
  return { code: line.slice(0, cut), comment: line.slice(cut) };
}

function isPureTextNote(trimmed: string, variables: ReadonlyMap<string, number>): boolean {
  if (!trimmed) return true;
  if (variables.has(trimmed)) return false;
  const lower = trimmed.toLowerCase();
  if (
    SUMMARY_SUM_KEYWORDS.has(lower) ||
    SUMMARY_AVG_KEYWORDS.has(lower) ||
    SUMMARY_COUNT_KEYWORDS.has(lower) ||
    PREV_KEYWORDS.has(lower) ||
    lower in BUILTIN_CONSTANTS
  ) {
    return false;
  }
  // 含数字或数学运算符时视为表达式而非纯文字
  if (/[\d+\-*/^%=()]/.test(trimmed)) return false;
  // 含有函数调用或行引用时视为表达式
  if (/^_\d+$/.test(trimmed)) return false;
  return true;
}

const ASSIGN_START_PATTERN = /^[\p{L}_$][\p{L}\p{N}_$]*\s*=/u;

/** 将单行按顶层 `;` 或赋值前 `,` 拆分为多条子语句（不破坏千分位与函数参数）。 */
function splitStatements(normalized: string): string[] {
  const parts: string[] = [];
  let start = 0;
  let parenDepth = 0;
  for (let i = 0; i < normalized.length; i++) {
    const ch = normalized[i]!;
    if (ch === "(") {
      parenDepth++;
      continue;
    }
    if (ch === ")") {
      if (parenDepth > 0) parenDepth--;
      continue;
    }
    if (parenDepth !== 0) continue;
    if (ch === ";") {
      const piece = normalized.slice(start, i).trim();
      if (piece) parts.push(piece);
      start = i + 1;
      continue;
    }
    if (ch === ",") {
      const rest = normalized.slice(i + 1).trimStart();
      if (ASSIGN_START_PATTERN.test(rest)) {
        const piece = normalized.slice(start, i).trim();
        if (piece) parts.push(piece);
        start = i + 1;
      }
    }
  }
  const tail = normalized.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function isIncompleteInput(stmt: string, error?: string): boolean {
  const trimmed = stmt.trim();
  if (!trimmed) return true;
  if (/[+\-*/^=(,:;]$/.test(trimmed)) return true;
  if (/[\d)%]\s*[xX]$/.test(trimmed)) return true;
  if (error && (error === "表达式不完整" || error.includes("缺少右括号"))) return true;
  return false;
}

/** 逐行计算整张稿纸：支持单行多变量赋值、备注、标签、百分比、上行续算、合计/平均。 */
export function evaluateSheet(
  content: string,
  options: { precision: number; thousands: boolean },
): SheetEvalResult {
  const rawLines = content.split(/\r?\n/);
  const variables = new Map<string, number>();
  const lineValues = new Map<number, number>();
  const allValues: number[] = [];
  let blockValues: number[] = [];
  let lastValue: number | null = null;

  const lines: SheetLineResult[] = rawLines.map((source, idx) => {
    const lineNumber = idx + 1;
    const trimmedRaw = source.trim();

    if (!trimmedRaw) {
      blockValues = [];
      return {
        lineNumber,
        source,
        kind: "blank",
        text: "",
        raw: "",
        rmb: "",
        error: "",
      };
    }

    if (trimmedRaw.startsWith("#") || trimmedRaw.startsWith("//")) {
      if (trimmedRaw.startsWith("#")) blockValues = [];
      return {
        lineNumber,
        source,
        kind: "comment",
        text: "",
        raw: "",
        rmb: "",
        error: "",
      };
    }

    const { code } = stripInlineComment(source);
    const normalized = normalizeExpression(code).trim();
    if (!normalized) {
      return {
        lineNumber,
        source,
        kind: "comment",
        text: "",
        raw: "",
        rmb: "",
        error: "",
      };
    }

    const statements = splitStatements(normalized);
    let lineValue: number | undefined;
    let lineVarName: string | undefined;
    let lineIsSummary = false;

    for (const stmt of statements) {
      const env: EvalEnvironment = {
        variables,
        lastValue,
        lineValues,
        blockValues,
        allValues,
      };

      // 正在输入运算符或未闭合括号等不完整表达式时静默忽略，不提示错误
      if (isIncompleteInput(stmt)) {
        return {
          lineNumber,
          source,
          kind: "blank",
          text: "",
          raw: "",
          rmb: "",
          error: "",
        };
      }

      // 1. 变量赋值：`变量名 = 表达式`
      let variableName: string | undefined;
      let expr = stmt;
      const assignMatch = /^([\p{L}_$][\p{L}\p{N}_$]*)\s*=\s*(.+)$/u.exec(stmt);
      if (assignMatch) {
        variableName = assignMatch[1]!;
        expr = assignMatch[2]!.trim();
      } else {
        // 2. 标签前缀：`房租: 3200` 或 `买菜：12 + 45`
        const labelColonMatch = /^([^:+\-*/^%=()]+):\s*(.+)$/.exec(stmt);
        if (labelColonMatch) {
          const label = labelColonMatch[1]!.trim();
          const rhs = labelColonMatch[2]!.trim();
          if (label && rhs) {
            if (
              /^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(label) &&
              !(label.toLowerCase() in BUILTIN_FUNCTIONS)
            ) {
              variableName = label;
            }
            expr = rhs;
          }
        }
      }

      // 3. 单独的汇总关键词：合计 / 总计 / sum / avg / 平均 / count
      const exprLower = expr.toLowerCase();
      const isSummary =
        SUMMARY_SUM_KEYWORDS.has(exprLower) ||
        SUMMARY_AVG_KEYWORDS.has(exprLower) ||
        SUMMARY_COUNT_KEYWORDS.has(exprLower);

      // 4. 纯文字备注（不含数字、运算符、已定义变量或关键词）→ 静默忽略，不报红错
      if (
        statements.length === 1 &&
        !variableName &&
        !isSummary &&
        isPureTextNote(expr, variables)
      ) {
        return {
          lineNumber,
          source,
          kind: "text",
          text: "",
          raw: "",
          rmb: "",
          error: "",
        };
      }

      // 5. 行首运算符接力上一行结果：`* 2`、`/ 3`、`+ 50`、`- 20`（`-5` 保留为负数）
      if (lastValue !== null) {
        if (/^[*/^]/.test(expr) || /^[+-]\s+/.test(expr)) {
          expr = `ans ${expr}`;
        }
      }

      let result = evaluate(expr, env);

      // 6. 自然语言标签 + 算式：如 `房租 3200`、`午餐 25 + 18`
      if (!result.ok && !variableName) {
        const naturalMatch =
          /^([\p{Script=Han}][\p{Script=Han}\p{L}\p{N}_\-\s]*?)\s+([(\d.+-].*)$/u.exec(stmt);
        if (naturalMatch) {
          const candidateLabel = naturalMatch[1]!.trim();
          const candidateExpr = naturalMatch[2]!.trim();
          if (!variables.has(candidateLabel)) {
            const fallback = evaluate(candidateExpr, env);
            if (fallback.ok) {
              result = fallback;
              if (/^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(candidateLabel)) {
                variableName = candidateLabel;
              }
            }
          }
        }
      }

      if (!result.ok) {
        if (isIncompleteInput(stmt, result.error)) {
          return {
            lineNumber,
            source,
            kind: "blank",
            text: "",
            raw: "",
            rmb: "",
            error: "",
          };
        }
        return {
          lineNumber,
          source,
          kind: "error",
          text: "",
          raw: "",
          rmb: "",
          error: result.error,
        };
      }

      lineValue = result.value;
      lineVarName = variableName;
      lineIsSummary = isSummary;
      if (variableName) {
        variables.set(variableName, lineValue);
      }
      lastValue = lineValue;
    }

    if (lineValue === undefined) {
      return {
        lineNumber,
        source,
        kind: "blank",
        text: "",
        raw: "",
        rmb: "",
        error: "",
      };
    }

    lineValues.set(lineNumber, lineValue);
    if (!lineIsSummary) {
      blockValues.push(lineValue);
      allValues.push(lineValue);
    }

    return {
      lineNumber,
      source,
      kind: "value",
      value: lineValue,
      text: formatNumber(lineValue, options.precision, options.thousands),
      raw: formatNumber(lineValue, options.precision, false),
      rmb: toChineseRmb(lineValue),
      error: "",
      variableName: lineVarName,
      isSummary: lineIsSummary,
    };
  });

  const total =
    allValues.length > 0 ? cleanFloat(allValues.reduce((acc, item) => acc + item, 0)) : null;

  return {
    lines,
    total,
    totalText: total !== null ? formatNumber(total, options.precision, options.thousands) : "",
    totalRaw: total !== null ? formatNumber(total, options.precision, false) : "",
    validCount: allValues.length,
  };
}

/** 按设置格式化结果：保留位数、去掉多余的 0，可选千分位。 */
export function formatNumber(value: number, precision: number, thousands: boolean): string {
  const digits = Math.min(10, Math.max(0, Math.trunc(precision)));
  const rounded = Number(value.toFixed(digits));
  const safe = Object.is(rounded, -0) ? 0 : rounded;
  const sign = safe < 0 ? "-" : "";
  const [integer = "0", decimal = ""] = Math.abs(safe).toFixed(digits).split(".");
  const trimmed = decimal.replace(/0+$/, "");
  const grouped = thousands ? integer.replace(/\B(?=(\d{3})+(?!\d))/g, ",") : integer;
  return `${sign}${grouped}${trimmed ? `.${trimmed}` : ""}`;
}

const RMB_DIGITS = ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"];
const RMB_RADICES = ["", "拾", "佰", "仟"];
const RMB_BIG_RADICES = ["", "万", "亿", "兆"];

/** 将金额转换为中文财务大写（如 12345.67 -> 壹万贰仟叁佰肆拾伍元陆角柒分）。 */
export function toChineseRmb(value: number): string {
  if (!Number.isFinite(value) || Math.abs(value) >= 1e14) return "";
  const negative = value < 0;
  const centsTotal = Math.round(Math.abs(value) * 100);
  if (centsTotal === 0) return "零元整";

  const integerPart = Math.floor(centsTotal / 100);
  const jiao = Math.floor((centsTotal % 100) / 10);
  const fen = centsTotal % 10;

  let output = negative ? "负" : "";

  if (integerPart > 0) {
    const intStr = String(integerPart);
    let zeroCount = 0;
    for (let i = 0; i < intStr.length; i++) {
      const p = intStr.length - 1 - i;
      const d = Number(intStr[i]);
      const quotient = Math.floor(p / 4);
      const modulus = p % 4;
      if (d === 0) {
        zeroCount++;
      } else {
        if (zeroCount > 0) output += RMB_DIGITS[0];
        zeroCount = 0;
        output += RMB_DIGITS[d]! + RMB_RADICES[modulus]!;
      }
      if (modulus === 0 && zeroCount < 4) {
        output += RMB_BIG_RADICES[quotient]!;
        zeroCount = 0;
      }
    }
    output += "元";
  }

  if (jiao === 0 && fen === 0) {
    output += "整";
  } else {
    if (jiao > 0) {
      output += `${RMB_DIGITS[jiao]}角`;
    } else if (integerPart > 0) {
      output += "零";
    }
    if (fen > 0) {
      output += `${RMB_DIGITS[fen]}分`;
    }
  }

  return output;
}

/** 判断输入是否像一条可计算表达式，用于打开页面时回填。 */
export function looksLikeExpression(text: string): boolean {
  const value = normalizeExpression(text).trim();
  return value.length > 0 && /^[\d\s.+\-*/^%()]+$/.test(value) && /[+\-*/^%]/.test(value);
}

export function stripCalcTrigger(query: string): string {
  const text = query.trim();
  if (!text) return "";
  if (/^[=＝]/.test(text)) return text.slice(1).trim();
  for (const trigger of ["计算稿纸", "计算", "calc", "稿纸"]) {
    if (!text.toLowerCase().startsWith(trigger)) continue;
    const rest = text.slice(trigger.length);
    if (!rest) return "";
    if (/^[\s:：=＝]/.test(rest)) return rest.replace(/^[\s:：=＝]+/, "");
  }
  return text;
}
