import { describe, expect, it } from "vite-plus/test";
import { isImagePath } from "../file-kind.js";

describe("isImagePath", () => {
  it("识别常见图片扩展名", () => {
    expect(isImagePath("C:\\pics\\a.PNG")).toBe(true);
    expect(isImagePath("/tmp/b.jpeg")).toBe(true);
    expect(isImagePath("c.webp")).toBe(true);
    expect(isImagePath("d.gif?x=1")).toBe(true);
  });

  it("普通文件不当作图片", () => {
    expect(isImagePath("README.md")).toBe(false);
    expect(isImagePath("archive.tar.gz")).toBe(false);
    expect(isImagePath("no-extension")).toBe(false);
  });
});
