import { describe, expect, it } from "vite-plus/test";
import {
  evaluate,
  evaluateSheet,
  formatNumber,
  looksLikeExpression,
  normalizeExpression,
  stripCalcTrigger,
  toChineseRmb,
} from "../expression.js";

describe("evaluate", () => {
  it("按优先级计算四则运算与幂运算", () => {
    expect(evaluate("1 + 2 * 3")).toEqual({ ok: true, value: 7 });
    expect(evaluate("(1 + 2) * 3")).toEqual({ ok: true, value: 9 });
    expect(evaluate("10 / 4")).toEqual({ ok: true, value: 2.5 });
    expect(evaluate("-3 + 5")).toEqual({ ok: true, value: 2 });
    expect(evaluate("2 * (3 - -4)")).toEqual({ ok: true, value: 14 });
    expect(evaluate("2^3^2")).toEqual({ ok: true, value: 512 });
    expect(evaluate("2 ** 10")).toEqual({ ok: true, value: 1024 });
    expect(evaluate("-2^2")).toEqual({ ok: true, value: -4 });
    expect(evaluate("(-2)^2")).toEqual({ ok: true, value: 4 });
    expect(evaluate("10 % 3")).toEqual({ ok: true, value: 1 });
  });

  it("支持全角符号、小数、千分位与中文数量单位", () => {
    expect(normalizeExpression("（1＋2）×3")).toBe("(1+2)*3");
    expect(evaluate("（1＋2）×3")).toEqual({ ok: true, value: 9 });
    expect(evaluate(".5 + .25")).toEqual({ ok: true, value: 0.75 });
    expect(evaluate("0.1 + 0.2")).toEqual({ ok: true, value: 0.3 });
    expect(evaluate("1,200 + 3,500.5")).toEqual({ ok: true, value: 4700.5 });
    expect(evaluate("1.5万 + 2千")).toEqual({ ok: true, value: 17000 });
    expect(evaluate("2^5+888+99x878.467")).toEqual({ ok: true, value: 87888.233 });
    expect(evaluate("55+88+7689*543")).toEqual({ ok: true, value: 4175270 });
  });

  it("支持百分比与隐式乘法", () => {
    expect(evaluate("100 + 10%")).toEqual({ ok: true, value: 110 });
    expect(evaluate("200 - 20%")).toEqual({ ok: true, value: 160 });
    expect(evaluate("200 * 85%")).toEqual({ ok: true, value: 170 });
    expect(evaluate("50%")).toEqual({ ok: true, value: 0.5 });
    expect(evaluate("2(3 + 4)")).toEqual({ ok: true, value: 14 });
    expect(evaluate("(1 + 2)(3 + 4)")).toEqual({ ok: true, value: 21 });
  });

  it("支持数学函数与常量", () => {
    expect(evaluate("sqrt(144)")).toEqual({ ok: true, value: 12 });
    expect(evaluate("max(3, 12, 7)")).toEqual({ ok: true, value: 12 });
    expect(evaluate("min(3, 12, 7)")).toEqual({ ok: true, value: 3 });
    expect(evaluate("avg(10, 20, 30)")).toEqual({ ok: true, value: 20 });
    expect(evaluate("round(3.14159, 2)")).toEqual({ ok: true, value: 3.14 });
    expect(evaluate("log10(1000)")).toEqual({ ok: true, value: 3 });
    expect(evaluate("log(8, 2)")).toEqual({ ok: true, value: 3 });
    expect(evaluate("abs(-9.5)")).toEqual({ ok: true, value: 9.5 });
    const piRes = evaluate("pi");
    expect(piRes.ok).toBe(true);
    if (piRes.ok) expect(piRes.value).toBeCloseTo(Math.PI, 8);
  });

  it("报告具体错误", () => {
    expect(evaluate("1 / 0")).toEqual({ ok: false, error: "除数不能为 0" });
    expect(evaluate("1 +")).toEqual({ ok: false, error: "表达式不完整" });
    expect(evaluate("(1 + 2")).toEqual({ ok: false, error: "缺少右括号 )" });
    expect(evaluate("1 + a")).toEqual({ ok: false, error: "未定义变量「a」" });
    expect(evaluate("")).toEqual({ ok: false, error: "请输入表达式" });
    expect(evaluate("sqrt(-1)")).toEqual({ ok: false, error: "负数不能开平方" });
  });

  it("拒绝尾随内容", () => {
    expect(evaluate("1 2")).toEqual({ ok: false, error: "第 3 个字符无法识别「2」" });
  });
});

describe("evaluateSheet", () => {
  it("支持变量赋值、注释、标签、百分比、上行接力与块汇总", () => {
    const content = [
      "# 一月预算",
      "房租 = 3200",
      "水电: 280 # 含燃气",
      "餐费 45 * 30",
      "合计",
      "",
      "原价 = 200",
      "折后 = 原价 * 80%",
      "+ 40",
      "平均",
    ].join("\n");

    const sheet = evaluateSheet(content, { precision: 2, thousands: true });
    expect(sheet.lines[0]?.kind).toBe("comment");
    expect(sheet.lines[1]).toMatchObject({ kind: "value", value: 3200, text: "3,200" });
    expect(sheet.lines[2]).toMatchObject({ kind: "value", value: 280, text: "280" });
    expect(sheet.lines[3]).toMatchObject({ kind: "value", value: 1350, text: "1,350" });
    expect(sheet.lines[4]).toMatchObject({
      kind: "value",
      value: 4830,
      text: "4,830",
      isSummary: true,
    });
    expect(sheet.lines[5]?.kind).toBe("blank");
    expect(sheet.lines[6]).toMatchObject({ kind: "value", value: 200 });
    expect(sheet.lines[7]).toMatchObject({ kind: "value", value: 160 });
    expect(sheet.lines[8]).toMatchObject({ kind: "value", value: 200 });
    expect(sheet.lines[9]).toMatchObject({
      kind: "value",
      value: 186.666666667,
      text: "186.67",
      isSummary: true,
    });
    expect(sheet.validCount).toBe(6);
    expect(sheet.total).toBe(5390);
    expect(sheet.totalText).toBe("5,390");
  });

  it("纯文字备注不报错误，负数行不被误判为上行减法", () => {
    const content = ["说明文字", "100", "-20", "- 20"].join("\n");
    const sheet = evaluateSheet(content, { precision: 2, thousands: false });
    expect(sheet.lines[0]?.kind).toBe("text");
    expect(sheet.lines[1]?.value).toBe(100);
    expect(sheet.lines[2]?.value).toBe(-20);
    expect(sheet.lines[3]?.value).toBe(-40);
  });

  it("支持一行定义多个变量（逗号或分号分隔，不破坏千分位）", () => {
    const content = [
      "a = 10, b = 20",
      "a + b",
      "单价 = 1,200，数量 = 3",
      "单价 * 数量",
      "x = 5; y = x * 2; x + y",
    ].join("\n");
    const sheet = evaluateSheet(content, { precision: 2, thousands: true });
    expect(sheet.lines[0]).toMatchObject({ kind: "value", value: 20 });
    expect(sheet.lines[1]).toMatchObject({ kind: "value", value: 30 });
    expect(sheet.lines[2]).toMatchObject({ kind: "value", value: 3 });
    expect(sheet.lines[3]).toMatchObject({ kind: "value", value: 3600, text: "3,600" });
    expect(sheet.lines[4]).toMatchObject({ kind: "value", value: 15 });
  });

  it("输入中的不完整表达式静默忽略，仅对真实计算错误提示", () => {
    const content = ["11*", "100 +", "(1 + 2", "a =", "99x", "sqrt(", "1 / 0"].join("\n");
    const sheet = evaluateSheet(content, { precision: 2, thousands: false });
    for (let i = 0; i < 6; i++) {
      expect(sheet.lines[i]?.kind, `line ${i + 1}`).toBe("blank");
      expect(sheet.lines[i]?.error, `line ${i + 1}`).toBe("");
    }
    expect(sheet.lines[6]).toMatchObject({ kind: "error", error: "除数不能为 0" });
  });
});

describe("toChineseRmb", () => {
  it("转换常见金额为财务大写", () => {
    expect(toChineseRmb(0)).toBe("零元整");
    expect(toChineseRmb(100)).toBe("壹佰元整");
    expect(toChineseRmb(12345.67)).toBe("壹万贰仟叁佰肆拾伍元陆角柒分");
    expect(toChineseRmb(100.05)).toBe("壹佰元零伍分");
    expect(toChineseRmb(-50.5)).toBe("负伍拾元伍角");
  });
});

describe("formatNumber", () => {
  it("按精度去掉多余的 0", () => {
    expect(formatNumber(1 / 3, 4, false)).toBe("0.3333");
    expect(formatNumber(2, 4, false)).toBe("2");
    expect(formatNumber(0.00001, 4, false)).toBe("0");
    expect(formatNumber(-0.00001, 4, false)).toBe("0");
  });

  it("支持千分位", () => {
    expect(formatNumber(1234567.5, 2, true)).toBe("1,234,567.5");
    expect(formatNumber(-1234, 0, true)).toBe("-1,234");
  });
});

describe("query parsing", () => {
  it("去掉计算触发词", () => {
    expect(stripCalcTrigger("计算 1+2")).toBe("1+2");
    expect(stripCalcTrigger("=1+2")).toBe("1+2");
    expect(stripCalcTrigger("calc: 2*3")).toBe("2*3");
    expect(stripCalcTrigger("1+2")).toBe("1+2");
  });

  it("识别表达式", () => {
    expect(looksLikeExpression("1+2")).toBe(true);
    expect(looksLikeExpression("100+10%")).toBe(true);
    expect(looksLikeExpression("(3)")).toBe(false);
    expect(looksLikeExpression("abc")).toBe(false);
  });
});
