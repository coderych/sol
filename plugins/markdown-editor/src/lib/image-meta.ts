export type ImageAlign = "left" | "center" | "right";
export type ImageStyle = "none" | "border" | "shadow";
export type ImageRotation = 0 | 90 | 180 | 270;

export interface ImageCropRect {
  /** 归一化左上角 X（0..1） */
  x: number;
  /** 归一化左上角 Y（0..1） */
  y: number;
  /** 归一化宽度（0..1） */
  w: number;
  /** 归一化高度（0..1） */
  h: number;
}

export interface ImageMeta {
  width?: number;
  height?: number;
  align?: ImageAlign;
  style?: ImageStyle;
  rotate?: ImageRotation;
  link?: string;
  showCaption?: boolean;
  crop?: ImageCropRect;
  title?: string;
}

const META_PREFIX = "sol-img:";
const MIN_CROP_FRACTION = 0.08;

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

function parsePositiveInt(raw: string | null): number | undefined {
  if (!raw) return undefined;
  const num = Number(raw);
  if (!Number.isFinite(num) || num <= 0) return undefined;
  return Math.round(num);
}

function parseAlign(raw: string | null): ImageAlign | undefined {
  if (raw === "left" || raw === "center" || raw === "right") return raw;
  return undefined;
}

function parseStyle(raw: string | null): ImageStyle | undefined {
  if (raw === "none" || raw === "border" || raw === "shadow") return raw;
  return undefined;
}

function parseRotation(raw: string | null): ImageRotation | undefined {
  const num = Number(raw);
  if (num === 90 || num === 180 || num === 270) return num;
  return undefined;
}

function parseCrop(raw: string | null): ImageCropRect | undefined {
  if (!raw) return undefined;
  const parts = raw.split(",").map((part) => Number(part));
  if (parts.length !== 4 || parts.some((n) => !Number.isFinite(n))) return undefined;
  const [rawX, rawY, rawW, rawH] = parts as [number, number, number, number];
  const x = clamp(rawX, 0, 1 - MIN_CROP_FRACTION);
  const y = clamp(rawY, 0, 1 - MIN_CROP_FRACTION);
  const w = clamp(rawW, MIN_CROP_FRACTION, 1 - x);
  const h = clamp(rawH, MIN_CROP_FRACTION, 1 - y);
  if (x <= 0.001 && y <= 0.001 && w >= 0.999 && h >= 0.999) return undefined;
  return {
    x: Number(x.toFixed(4)),
    y: Number(y.toFixed(4)),
    w: Number(w.toFixed(4)),
    h: Number(h.toFixed(4)),
  };
}

/**
 * 解析 Markdown 图片 title 中编码的富样式元数据。
 * 格式示例：`sol-img:w=560&align=center&style=shadow&cap=1`
 * 普通非元数据 title 原样保存在 `meta.title` 中。
 */
export function parseImageMeta(rawTitle: string | null | undefined): ImageMeta {
  const trimmed = (rawTitle ?? "").trim();
  if (!trimmed) return {};
  if (!trimmed.startsWith(META_PREFIX)) {
    return { title: trimmed };
  }
  const params = new URLSearchParams(trimmed.slice(META_PREFIX.length));
  const meta: ImageMeta = {};
  const width = parsePositiveInt(params.get("w"));
  const height = parsePositiveInt(params.get("h"));
  const align = parseAlign(params.get("align"));
  const style = parseStyle(params.get("style"));
  const rotate = parseRotation(params.get("rot"));
  const link = params.get("link")?.trim();
  const cap = params.get("cap");
  const crop = parseCrop(params.get("crop"));
  const plainTitle = params.get("t")?.trim();

  if (width) meta.width = width;
  if (height) meta.height = height;
  if (align && align !== "left") meta.align = align;
  if (style && style !== "none") meta.style = style;
  if (rotate) meta.rotate = rotate;
  if (link) meta.link = link;
  if (cap === "1") meta.showCaption = true;
  if (crop) meta.crop = crop;
  if (plainTitle) meta.title = plainTitle;
  return meta;
}

/**
 * 将图片富样式元数据序列化为 CommonMark 安全的 title 字符串。
 * 若全部为默认值则返回空字符串，不污染标准 Markdown 输出。
 */
export function serializeImageMeta(meta: ImageMeta): string {
  const params = new URLSearchParams();
  if (meta.width && Number.isFinite(meta.width) && meta.width > 0) {
    params.set("w", String(Math.round(meta.width)));
  }
  if (meta.height && Number.isFinite(meta.height) && meta.height > 0) {
    params.set("h", String(Math.round(meta.height)));
  }
  if (meta.align && meta.align !== "left") {
    params.set("align", meta.align);
  }
  if (meta.style && meta.style !== "none") {
    params.set("style", meta.style);
  }
  if (meta.rotate) {
    params.set("rot", String(meta.rotate));
  }
  if (meta.link?.trim()) {
    params.set("link", meta.link.trim());
  }
  if (meta.showCaption) {
    params.set("cap", "1");
  }
  if (meta.crop) {
    const normalized = parseCrop(`${meta.crop.x},${meta.crop.y},${meta.crop.w},${meta.crop.h}`);
    if (normalized) {
      params.set("crop", `${normalized.x},${normalized.y},${normalized.w},${normalized.h}`);
    }
  }
  const hasRich = Array.from(params.keys()).length > 0;
  if (!hasRich) {
    return meta.title?.trim() ?? "";
  }
  if (meta.title?.trim()) {
    params.set("t", meta.title.trim());
  }
  return `${META_PREFIX}${params.toString()}`;
}

/** 合并当前图片 title 元数据与局部更新并返回新 title。 */
export function mergeImageMeta(
  currentTitle: string | null | undefined,
  patch: Partial<ImageMeta>,
): string {
  const next: ImageMeta = { ...parseImageMeta(currentTitle), ...patch };
  return serializeImageMeta(next);
}

export type CropHandle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w" | "move";

/**
 * 根据拖拽手柄与归一化增量计算合法裁剪框（始终约束在 [0, 1] 且不小于最小尺寸）。
 */
export function updateCropRect(
  start: ImageCropRect,
  handle: CropHandle,
  dxFrac: number,
  dyFrac: number,
): ImageCropRect {
  let { x, y, w, h } = start;
  const right = x + w;
  const bottom = y + h;

  if (handle === "move") {
    x = clamp(start.x + dxFrac, 0, 1 - start.w);
    y = clamp(start.y + dyFrac, 0, 1 - start.h);
    return {
      x: Number(x.toFixed(4)),
      y: Number(y.toFixed(4)),
      w: Number(start.w.toFixed(4)),
      h: Number(start.h.toFixed(4)),
    };
  }

  if (handle.includes("w")) {
    const nextX = clamp(start.x + dxFrac, 0, right - MIN_CROP_FRACTION);
    w = right - nextX;
    x = nextX;
  }
  if (handle.includes("e")) {
    w = clamp(start.w + dxFrac, MIN_CROP_FRACTION, 1 - x);
  }
  if (handle.includes("n")) {
    const nextY = clamp(start.y + dyFrac, 0, bottom - MIN_CROP_FRACTION);
    h = bottom - nextY;
    y = nextY;
  }
  if (handle.includes("s")) {
    h = clamp(start.h + dyFrac, MIN_CROP_FRACTION, 1 - y);
  }

  return {
    x: Number(x.toFixed(4)),
    y: Number(y.toFixed(4)),
    w: Number(w.toFixed(4)),
    h: Number(h.toFixed(4)),
  };
}

/** 根据拖拽方向计算缩放后的目标宽高（角手柄保持比例，边手柄可独立调整）。 */
export function computeResizedDimensions(
  startWidth: number,
  startHeight: number,
  handle: "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w",
  dx: number,
  dy: number,
  maxWidth: number,
): { width: number; height?: number } {
  const minSize = 36;
  const clampedMaxW = Math.max(minSize, Math.round(maxWidth));
  const aspect = startWidth > 0 && startHeight > 0 ? startWidth / startHeight : 1;

  if (handle === "e" || handle === "w") {
    const signedDx = handle === "w" ? -dx : dx;
    const width = Math.round(clamp(startWidth + signedDx, minSize, clampedMaxW));
    return { width };
  }

  if (handle === "n" || handle === "s") {
    const signedDy = handle === "n" ? -dy : dy;
    const height = Math.round(clamp(startHeight + signedDy, minSize, 2400));
    const width = Math.round(clamp(height * aspect, minSize, clampedMaxW));
    return { width, height };
  }

  // 四个角手柄：按原始宽高比等比缩放
  const signedDx = handle === "nw" || handle === "sw" ? -dx : dx;
  const signedDy = handle === "nw" || handle === "ne" ? -dy : dy;
  const deltaW = Math.abs(signedDx) >= Math.abs(signedDy * aspect) ? signedDx : signedDy * aspect;
  const width = Math.round(clamp(startWidth + deltaW, minSize, clampedMaxW));
  return { width };
}
