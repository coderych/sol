import { expect, it } from "vite-plus/test";
import { extractIconColors } from "../icon-colors.js";

type Pixel = [number, number, number, number];
const transparent: Pixel = [255, 0, 0, 0];

function image(width: number, height: number, pixel: (x: number, y: number) => Pixel) {
  const pixels = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) pixels.set(pixel(x, y), (y * width + x) * 4);
  }
  return extractIconColors(pixels, width, height);
}

it("方形图标使用外缘原色，中心标志的颜色不影响底色", () => {
  expect(
    image(32, 32, (x, y) =>
      x >= 8 && x < 24 && y >= 8 && y < 24 ? [255, 150, 20, 255] : [52, 52, 52, 255],
    ),
  ).toEqual({
    background: "rgb(52, 52, 52)",
    bounds: { left: 0, top: 0, width: 1, height: 1 },
  });
});

it("带透明留白和圆角的方形图标仍使用绿色外缘", () => {
  expect(
    image(32, 32, (x, y) => {
      if (x < 2 || x > 29 || y < 2 || y > 29) return transparent;
      const dx = x - Math.max(8, Math.min(x, 23));
      const dy = y - Math.max(8, Math.min(y, 23));
      if (dx * dx + dy * dy > 36) return transparent;
      return x >= 10 && x <= 21 && y >= 10 && y <= 21 ? [255, 255, 255, 255] : [21, 183, 76, 255];
    }),
  ).toEqual({
    background: "rgb(21, 183, 76)",
    bounds: { left: 2 / 32, top: 2 / 32, width: 28 / 32, height: 28 / 32 },
  });
});

it("自带渐变底色的方形图标铺满底板，保留原图而不补一圈单色", () => {
  const colors = image(96, 96, (x, y) => {
    if (x < 4 || x > 91 || y < 4 || y > 91) return transparent;
    return [2, 227 - Math.round((y - 4) * 0.4), 111, 255];
  });
  expect(colors?.bounds).toEqual({
    left: 4 / 96,
    top: 4 / 96,
    width: 88 / 96,
    height: 88 / 96,
  });
});

it("透明底的圆形彩色标志使用中性底色", () => {
  expect(
    image(32, 32, (x, y) =>
      (x - 15.5) ** 2 + (y - 15.5) ** 2 < 14 ** 2 ? [20, 100, 240, 255] : transparent,
    ),
  ).toEqual({ background: "#f2f2f2" });
});

it.each<Pixel>([
  [250, 225, 120, 255],
  [140, 245, 245, 255],
])("明亮的彩色标志（%s, %s, %s）使用浅灰底板", (red, green, blue, alpha) => {
  expect(
    image(32, 32, (x, y) =>
      x >= 8 && x < 24 && y >= 4 && y < 28 ? [red, green, blue, alpha] : transparent,
    ),
  ).toEqual({ background: "#f2f2f2" });
});

it("有灰色文字和蓝色标记的白色文件图标使用浅灰底板", () => {
  expect(
    image(32, 32, (x, y) => {
      if (x < 8 || x >= 24 || y < 4 || y >= 28) return transparent;
      if (x >= 20 && y >= 23) return [0, 122, 204, 255];
      if (x >= 11 && x < 21 && y >= 10 && y < 21 && y % 3 === 1) return [160, 160, 160, 255];
      return [242, 242, 242, 255];
    }),
  ).toEqual({ background: "#f2f2f2" });
});

it("颜色接近浅灰底板的浅灰标志使用深灰底色", () => {
  expect(
    image(32, 32, (x, y) =>
      (x - 15.5) ** 2 + (y - 15.5) ** 2 < 14 ** 2 ? [230, 230, 230, 255] : transparent,
    ),
  ).toEqual({ background: "#525252" });
});

it("白色标志使用深灰底色以保持可见", () => {
  expect(
    image(32, 32, (x, y) =>
      (x - 15.5) ** 2 + (y - 15.5) ** 2 < 14 ** 2 ? [255, 255, 255, 255] : transparent,
    ),
  ).toEqual({ background: "#525252" });
});

it("白色方框线稿不会被误判为自带方形底板", () => {
  expect(
    image(32, 32, (x, y) =>
      x < 3 || x > 28 || y < 3 || y > 28 ? [255, 255, 255, 255] : transparent,
    ),
  ).toEqual({ background: "#525252" });
});

it("半透明白色标志同样使用深灰底色", () => {
  expect(
    image(32, 32, (x, y) =>
      (x - 15.5) ** 2 + (y - 15.5) ** 2 < 14 ** 2 ? [255, 255, 255, 80] : transparent,
    ),
  ).toEqual({ background: "#525252" });
});

it("非正方形图片保持原始比例并使用中性底色", () => {
  expect(image(32, 16, () => [20, 100, 240, 255])).toEqual({ background: "#f2f2f2" });
});

it("完全透明的图片不会提取到颜色", () => {
  expect(image(32, 32, () => transparent)).toBeNull();
});
