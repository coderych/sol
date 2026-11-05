import { describe, expect, it } from "vite-plus/test";
import { resolveSearchKey, type SearchKeyEventLike } from "../search-keyboard.js";

function key(partial: Partial<SearchKeyEventLike>): SearchKeyEventLike {
  return {
    key: "",
    code: "",
    altKey: false,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    ...partial,
  };
}

describe("resolveSearchKey", () => {
  it("数字、版本与 IPv6 查询禁用 Alt 快选，IME 229 不执行", () => {
    for (const query of ["123", "1.2.3", "192.168.1.1", "2001:db8::1"]) {
      expect(
        resolveSearchKey(key({ key: "1", code: "Digit1", altKey: true }), false, query),
      ).toEqual({ type: "none" });
    }
    expect(resolveSearchKey(key({ key: "Enter", keyCode: 229 }), false)).toEqual({
      type: "ignore",
    });
  });
  it("IME 组合期间忽略 Enter 与方向键", () => {
    expect(resolveSearchKey(key({ key: "Enter", isComposing: true }), false)).toEqual({
      type: "ignore",
    });
    expect(resolveSearchKey(key({ key: "ArrowDown" }), true)).toEqual({ type: "ignore" });
  });

  it("Escape、方向键、Enter 与粘贴", () => {
    expect(resolveSearchKey(key({ key: "Escape" }), false)).toEqual({ type: "escape" });
    expect(resolveSearchKey(key({ key: "ArrowDown" }), false)).toEqual({
      type: "move",
      delta: 1,
    });
    expect(resolveSearchKey(key({ key: "ArrowUp" }), false)).toEqual({
      type: "move",
      delta: -1,
    });
    expect(resolveSearchKey(key({ key: "Enter" }), false)).toEqual({ type: "execute" });
    expect(resolveSearchKey(key({ key: "ArrowRight" }), false)).toEqual({
      type: "move-horizontal",
      delta: 1,
    });
    expect(resolveSearchKey(key({ key: "ArrowLeft" }), false)).toEqual({
      type: "move-horizontal",
      delta: -1,
    });
    expect(resolveSearchKey(key({ key: "Tab" }), false)).toEqual({ type: "complete" });
    expect(resolveSearchKey(key({ key: "Tab", shiftKey: true }), false)).toEqual({ type: "none" });
    expect(resolveSearchKey(key({ key: "v", ctrlKey: true }), false)).toEqual({
      type: "paste",
    });
    expect(resolveSearchKey(key({ key: "v", metaKey: true }), false)).toEqual({
      type: "paste",
    });
    expect(resolveSearchKey(key({ key: "v", ctrlKey: true, shiftKey: true }), false)).toEqual({
      type: "paste",
    });
  });

  it("Alt+数字产生快选，裸数字保持输入", () => {
    expect(resolveSearchKey(key({ key: "3", code: "Digit3", altKey: true }), false)).toEqual({
      type: "quick",
      index: 2,
    });
    expect(resolveSearchKey(key({ key: "3", code: "Digit3" }), false)).toEqual({ type: "none" });
  });

  it("普通输入不拦截", () => {
    expect(resolveSearchKey(key({ key: "a", code: "KeyA" }), false)).toEqual({ type: "none" });
  });

  it("空格默认保持输入，启用配置后执行选中结果", () => {
    const space = key({ key: " ", code: "Space" });
    expect(resolveSearchKey(space, false, "chrome")).toEqual({ type: "none" });
    expect(resolveSearchKey(space, false, "chrome", true)).toEqual({ type: "execute" });
  });

  it.each(["altKey", "ctrlKey", "metaKey", "shiftKey"] as const)(
    "启用空格打开也不拦截 %s 组合键",
    (modifier) => {
      expect(
        resolveSearchKey(key({ key: " ", code: "Space", [modifier]: true }), false, "", true),
      ).toEqual({ type: "none" });
    },
  );

  it("启用空格打开后仍忽略 IME 组合输入", () => {
    expect(resolveSearchKey(key({ key: " " }), true, "", true)).toEqual({ type: "ignore" });
    expect(resolveSearchKey(key({ key: " ", isComposing: true }), false, "", true)).toEqual({
      type: "ignore",
    });
    expect(resolveSearchKey(key({ key: " ", keyCode: 229 }), false, "", true)).toEqual({
      type: "ignore",
    });
  });
});
