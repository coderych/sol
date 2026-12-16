export interface IconColors {
  background: string;
  bounds?: { left: number; top: number; width: number; height: number };
}

const MAX_CACHE_ENTRIES = 512;
const cache = new Map<string, IconColors | null>();

export function extractIconColors(
  pixels: Uint8ClampedArray,
  width: number,
  height: number,
): IconColors | null {
  let left = width;
  let right = 0;
  let top = height;
  let bottom = 0;
  let visible = 0;
  let neutralWeight = 0;
  let weight = 0;

  for (let index = 0; index < pixels.length; index += 4) {
    const red = pixels[index]!;
    const green = pixels[index + 1]!;
    const blue = pixels[index + 2]!;
    const alpha = pixels[index + 3]!;
    if (!alpha) continue;
    if (Math.max(Math.abs(red - 242), Math.abs(green - 242), Math.abs(blue - 242)) <= 32) {
      neutralWeight += alpha;
    }
    weight += alpha;
    if (alpha < 128) continue;
    const x = (index / 4) % width;
    const y = Math.floor(index / 4 / width);
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
    visible++;
  }

  if (!weight) return null;
  // 仅当可见像素几乎全与浅灰底板相近时反转，保留亮色和带文字/彩色标记的图标。
  const neutral = { background: neutralWeight / weight >= 0.95 ? "#525252" : "#f2f2f2" };
  if (!visible) return neutral;
  const boxWidth = right - left + 1;
  const boxHeight = bottom - top + 1;
  if (
    Math.min(boxWidth, boxHeight) < 6 ||
    boxWidth / boxHeight < 0.85 ||
    boxWidth / boxHeight > 1.18 ||
    visible / (boxWidth * boxHeight) < 0.75
  ) {
    return neutral;
  }

  // 在不透明轮廓内取四条边，跳过透明留白和圆角。
  const inset = Math.max(1, Math.round(Math.min(boxWidth, boxHeight) * 0.04));
  const sides: number[][] = [[], [], [], []];
  for (let x = left + Math.ceil(boxWidth * 0.12); x <= right - Math.ceil(boxWidth * 0.12); x++) {
    sides[0]!.push(((top + inset) * width + x) * 4);
    sides[1]!.push(((bottom - inset) * width + x) * 4);
  }
  for (let y = top + Math.ceil(boxHeight * 0.12); y <= bottom - Math.ceil(boxHeight * 0.12); y++) {
    sides[2]!.push((y * width + left + inset) * 4);
    sides[3]!.push((y * width + right - inset) * 4);
  }
  if (
    sides.some(
      (side) => side.filter((index) => pixels[index + 3]! >= 192).length / side.length < 0.75,
    )
  ) {
    return neutral;
  }

  const counts = new Map<number, number>();
  let edgeColor = 0;
  let most = 0;
  for (const index of sides.flat()) {
    if (pixels[index + 3]! < 192) continue;
    const color = (pixels[index]! << 16) | (pixels[index + 1]! << 8) | pixels[index + 2]!;
    const count = (counts.get(color) ?? 0) + 1;
    counts.set(color, count);
    if (count > most) {
      edgeColor = color;
      most = count;
    }
  }
  return {
    background: `rgb(${edgeColor >> 16}, ${(edgeColor >> 8) & 255}, ${edgeColor & 255})`,
    bounds: {
      left: left / width,
      top: top / height,
      width: boxWidth / width,
      height: boxHeight / height,
    },
  };
}

export function imageIconColors(image: HTMLImageElement): IconColors | null {
  const source = image.currentSrc || image.src;
  if (cache.has(source)) {
    const hit = cache.get(source) ?? null;
    cache.delete(source);
    cache.set(source, hit);
    return hit;
  }

  let colors: IconColors | null = null;
  try {
    const canvas = document.createElement("canvas");
    const scale = Math.min(1, 128 / Math.max(image.naturalWidth, image.naturalHeight));
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (context) {
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      colors = extractIconColors(
        context.getImageData(0, 0, canvas.width, canvas.height).data,
        canvas.width,
        canvas.height,
      );
    }
  } catch {
    // 不允许读取像素的图片继续使用中性底板。
  }
  if (cache.size >= MAX_CACHE_ENTRIES) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  cache.set(source, colors);
  return colors;
}
