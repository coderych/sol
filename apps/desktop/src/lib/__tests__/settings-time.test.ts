import { describe, expect, it } from "vite-plus/test";
import { autoPasteWindowMs, clearSearchIdleDelay, returnToSearchDelay } from "../settings-time.js";

describe("settings-time", () => {
  it("自动粘贴时间窗按秒换算", () => {
    expect(autoPasteWindowMs(0)).toBe(0);
    expect(autoPasteWindowMs(3)).toBe(3000);
    expect(autoPasteWindowMs(10)).toBe(10000);
  });

  it("自动返回搜索区分立即、延时与从不", () => {
    expect(returnToSearchDelay("immediate")).toBe(0);
    expect(returnToSearchDelay("30s")).toBe(30_000);
    expect(returnToSearchDelay("3m")).toBe(180_000);
    expect(returnToSearchDelay("never")).toBeNull();
  });

  it("自动清空区分立即、延时与从不", () => {
    expect(clearSearchIdleDelay("onShow")).toBeNull();
    expect(clearSearchIdleDelay("immediate")).toBe(0);
    expect(clearSearchIdleDelay("2m")).toBe(120_000);
    expect(clearSearchIdleDelay("never")).toBeNull();
  });
});
