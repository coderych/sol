import { describe, expect, it } from "vite-plus/test";
import manifest from "../../../sol.plugin.json" with { type: "json" };

interface TextMatchRule {
  type: string;
  minLength?: number;
  regexp: string;
  regexpFlags?: string;
}

const padCommand = manifest.commands.find((cmd) => cmd.code === "pad");
const padTextRules: TextMatchRule[] = (padCommand?.matches ?? []).flatMap((rule) =>
  rule.type === "text" && "regexp" in rule && typeof rule.regexp === "string"
    ? [
        {
          type: rule.type,
          minLength: "minLength" in rule ? rule.minLength : undefined,
          regexp: rule.regexp,
          regexpFlags: "regexpFlags" in rule ? rule.regexpFlags : undefined,
        },
      ]
    : [],
);

function matchesPadFormula(input: string): boolean {
  return padTextRules.some((rule) => {
    if (rule.minLength && input.length < rule.minLength) return false;
    return new RegExp(rule.regexp, rule.regexpFlags ?? "").test(input);
  });
}

describe("sol.plugin.json formula matching", () => {
  it("所有文本匹配正则均符合安全子集约束", () => {
    expect(padTextRules.length).toBeGreaterThanOrEqual(3);
    for (const rule of padTextRules) {
      const pattern = rule.regexp;
      expect(pattern.length).toBeLessThanOrEqual(200);
      expect(/\\[1-9]/.test(pattern)).toBe(false);
      expect(/\(\?[<>=!]|\(\?\(|\(\?>|\(\?R|\(\?&/.test(pattern)).toBe(false);
      expect(/\([^)]*[+*][^)]*\)\s*(?:[+*]|\{\d*,?\d*\})/.test(pattern)).toBe(false);
      expect(/\([^)]*\|[^)]*\)\s*(?:[+*]|\{\d*,?\d*\})/.test(pattern)).toBe(false);
      expect(() => new RegExp(pattern, rule.regexpFlags ?? "")).not.toThrow();
    }
  });

  it("匹配常见数学公式、百分比、函数与等号表达式", () => {
    const positives = [
      "11*",
      "1+",
      "(1+2)*",
      "100%",
      "1+2",
      "1 + 2 * 3",
      "(1 + 2) * 3",
      "-5 + 10",
      "100 + 10%",
      "200 * 85%",
      "2^10",
      "10 % 3",
      "1,200 + 3,500",
      "1.5万 * 12",
      "2^5+888+99x878.467",
      "（1＋2）×3",
      "sqrt(144)",
      "round(3.14159, 2)",
      "AVG(10, 20)",
      "=1+2",
      "= 100 * 3",
    ];
    for (const sample of positives) {
      expect(matchesPadFormula(sample), `expected "${sample}" to match`).toBe(true);
    }
  });

  it("不误匹配普通文本、纯数字、网址与路径", () => {
    const negatives = [
      "hello world",
      "123456",
      "https://example.com/a+b",
      "C:\\Users\\demo\\file.txt",
      "user@example.com",
      "chrome",
    ];
    for (const sample of negatives) {
      expect(matchesPadFormula(sample), `expected "${sample}" not to match`).toBe(false);
    }
  });
});
