import { sol } from "@sol/sdk";
import type { ImageCropRect } from "./image-meta.js";

/**
 * 零卡顿本地图片资产存储与对象 URL 缓存：
 * - 粘贴/拖拽/裁剪/旋转的图片不直接把几 MB 的 base64 塞进 Markdown 文本，
 *   而是压缩后持久化到插件私有文件区 `images/<id>.img`，正文仅写入轻量引用 `sol-img://<id>`；
 * - 渲染层优先从内存 `blob:` URL 缓存同步命中，消除重复解码与大字符串响应式卡顿。
 */

export const SOL_IMAGE_SCHEME = "sol-img://";
const IMAGE_STORAGE_PREFIX = "images/";
const MAX_IMAGE_EDGE = 2560;
const WEBP_QUALITY = 0.9;

const objectUrlCache = new Map<string, string>();
const pendingReads = new Map<string, Promise<string | null>>();
const dataUrlBlobCache = new Map<string, string>();

let idSeq = 0;

export function isSolImageRef(src: string): boolean {
  return src.startsWith(SOL_IMAGE_SCHEME);
}

function storageKeyOf(src: string): string | null {
  if (!isSolImageRef(src)) return null;
  const id = src.slice(SOL_IMAGE_SCHEME.length).trim();
  if (!id || !/^[A-Za-z0-9_-]+$/.test(id)) return null;
  return `${IMAGE_STORAGE_PREFIX}${id}.img`;
}

function generateImageId(): string {
  idSeq += 1;
  const time = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 8);
  return `img-${time}-${idSeq.toString(36)}${rand}`;
}

function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(reader.error ?? new Error("读取图片失败"));
    reader.readAsDataURL(blob);
  });
}

function dataUrlToBlob(dataUrl: string): Blob | null {
  const comma = dataUrl.indexOf(",");
  if (comma < 0) return null;
  const header = dataUrl.slice(0, comma);
  const body = dataUrl.slice(comma + 1);
  const mimeMatch = /^data:([^;]+)/i.exec(header);
  const mime = mimeMatch?.[1] || "image/png";
  try {
    const binary = atob(body);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) {
      bytes[i] = binary.charCodeAt(i);
    }
    return new Blob([bytes], { type: mime });
  } catch {
    return null;
  }
}

function loadHtmlImage(src: string, crossOrigin?: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    if (crossOrigin) img.crossOrigin = crossOrigin;
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("图片解码失败"));
    img.src = src;
  });
}

function canvasToBestBlob(canvas: HTMLCanvasElement, preferPng = false): Promise<Blob> {
  const tryEncode = (type: string, quality?: number): Promise<Blob | null> =>
    new Promise((resolve) => {
      canvas.toBlob((blob) => resolve(blob), type, quality);
    });

  return (async () => {
    if (!preferPng) {
      const webp = await tryEncode("image/webp", WEBP_QUALITY);
      if (webp && webp.type === "image/webp" && webp.size > 0) {
        return webp;
      }
    }
    const png = await tryEncode("image/png");
    if (png) return png;
    const jpeg = await tryEncode("image/jpeg", 0.92);
    if (jpeg) return jpeg;
    throw new Error("图片编码失败");
  })();
}

/**
 * 同步获取可用于 `<img src>` 的展示地址：
 * - `sol-img://` 命中内存缓存直接返回 `blob:` URL；
 * - 大段 `data:image/...` 转为缓存 `blob:` URL，避免浏览器在 DOM 更新时重复解码 base64；
 * - 普通 `https://` / `http://` / `blob:` 原样返回。
 */
export function getCachedImageDisplayUrl(src: string): string | null {
  if (!src) return null;
  if (isSolImageRef(src)) {
    return objectUrlCache.get(src) ?? null;
  }
  if (src.startsWith("data:image/")) {
    const cached = dataUrlBlobCache.get(src);
    if (cached) return cached;
    if (src.length > 8192) {
      const blob = dataUrlToBlob(src);
      if (blob) {
        const url = URL.createObjectURL(blob);
        dataUrlBlobCache.set(src, url);
        return url;
      }
    }
    return src;
  }
  if (/^(?:https?:|blob:)/i.test(src)) return src;
  return null;
}

/** 异步解析图片展示地址（用于首次加载已持久化的 `sol-img://` 资产）。 */
export async function resolveImageDisplayUrl(src: string): Promise<string | null> {
  const sync = getCachedImageDisplayUrl(src);
  if (sync) return sync;

  const key = storageKeyOf(src);
  if (!key) return null;

  const existing = pendingReads.get(src);
  if (existing) return existing;

  const task = (async () => {
    try {
      const dataUrl = await sol.storage.fileRead(key);
      if (!dataUrl || !dataUrl.startsWith("data:image/")) return null;
      const blob = dataUrlToBlob(dataUrl);
      if (!blob) return null;
      const url = URL.createObjectURL(blob);
      objectUrlCache.set(src, url);
      return url;
    } catch {
      return null;
    } finally {
      pendingReads.delete(src);
    }
  })();

  pendingReads.set(src, task);
  return task;
}

export interface StoredImageResult {
  src: string;
  displayUrl: string;
  width: number;
  height: number;
}

/**
 * 将图片 Blob 压缩、持久化到插件私有存储并立即返回轻量 `sol-img://` 引用与可用 `blob:` URL。
 */
export async function storeImageBlob(blob: Blob): Promise<StoredImageResult> {
  const tempUrl = URL.createObjectURL(blob);
  let width = 0;
  let height = 0;
  let finalBlob = blob;

  try {
    // GIF 动图直接原样保留，避免 Canvas 重绘丢帧
    if (blob.type === "image/gif") {
      const img = await loadHtmlImage(tempUrl);
      width = img.naturalWidth;
      height = img.naturalHeight;
    } else {
      const img = await loadHtmlImage(tempUrl);
      width = img.naturalWidth;
      height = img.naturalHeight;
      const maxDim = Math.max(width, height);
      const scale = maxDim > MAX_IMAGE_EDGE ? MAX_IMAGE_EDGE / maxDim : 1;
      const targetW = Math.max(1, Math.round(width * scale));
      const targetH = Math.max(1, Math.round(height * scale));
      const needsReencode = scale < 1 || blob.size > 180 * 1024 || blob.type === "image/bmp";
      if (needsReencode) {
        const canvas = document.createElement("canvas");
        canvas.width = targetW;
        canvas.height = targetH;
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.drawImage(img, 0, 0, targetW, targetH);
          const encoded = await canvasToBestBlob(canvas);
          if (encoded.size < blob.size || scale < 1) {
            finalBlob = encoded;
            width = targetW;
            height = targetH;
          }
        }
      }
    }
  } finally {
    URL.revokeObjectURL(tempUrl);
  }

  const id = generateImageId();
  const src = `${SOL_IMAGE_SCHEME}${id}`;
  const displayUrl = URL.createObjectURL(finalBlob);
  objectUrlCache.set(src, displayUrl);

  // 立即持久化，但不阻塞渲染帧外的 UI 交互
  const dataUrl = await blobToDataUrl(finalBlob);
  const key = storageKeyOf(src)!;
  await sol.storage.fileWrite(key, dataUrl);

  return { src, displayUrl, width, height };
}

/** 把粘贴或导入的 `data:image/...` 转存为轻量 `sol-img://` 资产。 */
export async function storeImageDataUrl(dataUrl: string): Promise<StoredImageResult | null> {
  const blob = dataUrlToBlob(dataUrl);
  if (!blob) return null;
  return storeImageBlob(blob);
}

/**
 * 按归一化裁剪框执行真实像素裁剪并生成新的 `sol-img://` 资产；
 * 若外部图片因跨域限制无法读取像素则返回 null，调用方可无缝降级为 CSS 裁剪元数据。
 */
export async function cropImageToAsset(
  displayUrl: string,
  crop: ImageCropRect,
): Promise<StoredImageResult | null> {
  try {
    const isRemote = /^https?:/i.test(displayUrl);
    const img = await loadHtmlImage(displayUrl, isRemote ? "anonymous" : undefined);
    const sx = Math.round(crop.x * img.naturalWidth);
    const sy = Math.round(crop.y * img.naturalHeight);
    const sw = Math.max(1, Math.round(crop.w * img.naturalWidth));
    const sh = Math.max(1, Math.round(crop.h * img.naturalHeight));

    const canvas = document.createElement("canvas");
    canvas.width = sw;
    canvas.height = sh;
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.drawImage(img, sx, sy, sw, sh, 0, 0, sw, sh);
    // 跨域污染检测：toBlob 会在 tainted canvas 上抛错或返回 null
    const blob = await canvasToBestBlob(canvas);
    return await storeImageBlob(blob);
  } catch {
    return null;
  }
}

/**
 * 顺时针旋转 90° 并生成新资产；若外部图片跨域受限则返回 null，调用方回退到 CSS 旋转元数据。
 */
export async function rotateImageToAsset(displayUrl: string): Promise<StoredImageResult | null> {
  try {
    const isRemote = /^https?:/i.test(displayUrl);
    const img = await loadHtmlImage(displayUrl, isRemote ? "anonymous" : undefined);
    const w = img.naturalWidth;
    const h = img.naturalHeight;
    if (!w || !h) return null;

    const canvas = document.createElement("canvas");
    canvas.width = h;
    canvas.height = w;
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.translate(h / 2, w / 2);
    ctx.rotate(Math.PI / 2);
    ctx.drawImage(img, -w / 2, -h / 2);
    const blob = await canvasToBestBlob(canvas);
    return await storeImageBlob(blob);
  } catch {
    return null;
  }
}

/** 从剪贴板或拖拽 DataTransfer 中提取图片文件与内联 base64 图片。 */
export function extractImagesFromTransfer(dt: DataTransfer | null): {
  files: File[];
  htmlDataUrls: string[];
} {
  const files: File[] = [];
  const htmlDataUrls: string[] = [];
  if (!dt) return { files, htmlDataUrls };

  if (dt.items && dt.items.length > 0) {
    for (const item of Array.from(dt.items)) {
      if (item.kind === "file" && item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) files.push(file);
      }
    }
  }
  if (!files.length && dt.files && dt.files.length > 0) {
    for (const file of Array.from(dt.files)) {
      if (file.type.startsWith("image/")) files.push(file);
    }
  }

  // 部分应用复制图片时同时写入 HTML <img src="data:image/..."> 但无独立 image/* File
  if (!files.length) {
    const html = dt.getData("text/html");
    if (html && html.includes("data:image/")) {
      const regex = /<img[^>]+src=["'](data:image\/[^"']+)["']/gi;
      let match: RegExpExecArray | null;
      while ((match = regex.exec(html)) !== null) {
        if (match[1]) htmlDataUrls.push(match[1]);
      }
    }
  }

  return { files, htmlDataUrls };
}
