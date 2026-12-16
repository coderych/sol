import type { DipRect, Point, ResizeDir } from "./geometry";
import { constrainPoint, resizeDipRect } from "./geometry";

export type AnnotationTool =
  | "select"
  | "rect"
  | "ellipse"
  | "arrow"
  | "line"
  | "pen"
  | "highlighter"
  | "mosaic"
  | "text"
  | "step";

export type MosaicStyle = "pixelate" | "blur";

export interface RectAnnotation {
  id: string;
  kind: "rect";
  x: number;
  y: number;
  width: number;
  height: number;
  color: string;
  strokeWidth: number;
  filled?: boolean;
}

export interface EllipseAnnotation {
  id: string;
  kind: "ellipse";
  x: number;
  y: number;
  width: number;
  height: number;
  color: string;
  strokeWidth: number;
  filled?: boolean;
}

export interface ArrowAnnotation {
  id: string;
  kind: "arrow";
  from: Point;
  to: Point;
  color: string;
  strokeWidth: number;
}

export interface LineAnnotation {
  id: string;
  kind: "line";
  from: Point;
  to: Point;
  color: string;
  strokeWidth: number;
}

export interface PenAnnotation {
  id: string;
  kind: "pen";
  points: Point[];
  color: string;
  strokeWidth: number;
}

export interface HighlighterAnnotation {
  id: string;
  kind: "highlighter";
  points: Point[];
  color: string;
  strokeWidth: number;
}

export interface MosaicAnnotation {
  id: string;
  kind: "mosaic";
  mode: MosaicStyle;
  points: Point[];
  brushSize: number;
  blockSize: number;
}

export interface TextAnnotation {
  id: string;
  kind: "text";
  x: number;
  y: number;
  text: string;
  color: string;
  fontSize: number;
  fontWeight?: 400 | 700;
}

export interface StepAnnotation {
  id: string;
  kind: "step";
  x: number;
  y: number;
  number: number;
  color: string;
  radius: number;
}

export type CanvasAnnotation =
  | RectAnnotation
  | EllipseAnnotation
  | ArrowAnnotation
  | LineAnnotation
  | PenAnnotation
  | HighlighterAnnotation
  | MosaicAnnotation
  | TextAnnotation
  | StepAnnotation;

export type AnnotationHandleId = ResizeDir | "start" | "end";

export interface AnnotationHandle {
  id: AnnotationHandleId;
  x: number;
  y: number;
  cursor: string;
}

export interface MosaicSourceCache {
  pixelateByBlock: Map<number, HTMLCanvasElement>;
  blurCanvas: HTMLCanvasElement | null;
}

export function createMosaicCache(): MosaicSourceCache {
  return {
    pixelateByBlock: new Map(),
    blurCanvas: null,
  };
}

export const TEXT_FONT_FAMILY =
  '"Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", system-ui, sans-serif';

const baselineOffsetCache = new Map<string, number>();

export function textLineHeight(fontSize: number): number {
  return Math.round(fontSize * 1.3);
}

function getCssBaselineOffset(fontSize: number, fontWeight: number): number {
  const key = `${fontWeight}-${fontSize}`;
  const cached = baselineOffsetCache.get(key);
  if (cached !== undefined) return cached;
  if (typeof document === "undefined" || !document.body) {
    return fontSize * 1.02;
  }
  const lh = textLineHeight(fontSize);
  const box = document.createElement("div");
  box.style.cssText = `position:fixed;left:-9999px;top:-9999px;visibility:hidden;margin:0;padding:0;border:0;white-space:pre;line-height:${lh}px;font-size:${fontSize}px;font-weight:${fontWeight};font-family:${TEXT_FONT_FAMILY};`;
  const text = document.createTextNode("国Mg");
  const marker = document.createElement("span");
  marker.style.cssText = "display:inline-block;width:0;height:0;vertical-align:baseline;";
  box.appendChild(text);
  box.appendChild(marker);
  document.body.appendChild(box);
  const boxRect = box.getBoundingClientRect();
  const markerRect = marker.getBoundingClientRect();
  document.body.removeChild(box);
  const offset = markerRect.bottom - boxRect.top;
  const valid = Number.isFinite(offset) && offset > 0 ? offset : fontSize * 1.02;
  baselineOffsetCache.set(key, valid);
  return valid;
}

let measureCanvasCtx: CanvasRenderingContext2D | null = null;
function getMeasureCtx(): CanvasRenderingContext2D | null {
  if (measureCanvasCtx) return measureCanvasCtx;
  if (typeof document === "undefined") return null;
  const c = document.createElement("canvas");
  measureCanvasCtx = c.getContext("2d");
  return measureCanvasCtx;
}

export function measureTextAnnotationBounds(item: TextAnnotation): DipRect {
  const lines = item.text.split("\n");
  const lineHeight = textLineHeight(item.fontSize);
  const weight = item.fontWeight ?? 400;
  const ctx = getMeasureCtx();
  let maxW = item.fontSize;
  if (ctx) {
    ctx.font = `${weight} ${item.fontSize}px ${TEXT_FONT_FAMILY}`;
    for (const line of lines) {
      maxW = Math.max(maxW, ctx.measureText(line).width);
    }
  } else {
    for (const line of lines) {
      maxW = Math.max(maxW, line.length * item.fontSize * 0.72);
    }
  }
  return {
    left: item.x,
    top: item.y,
    width: Math.max(20, maxW + 4),
    height: Math.max(lineHeight, lines.length * lineHeight),
  };
}

export function getAnnotationBounds(item: CanvasAnnotation): DipRect {
  switch (item.kind) {
    case "rect":
    case "ellipse":
      return { left: item.x, top: item.y, width: item.width, height: item.height };
    case "arrow":
    case "line": {
      const minX = Math.min(item.from.x, item.to.x);
      const minY = Math.min(item.from.y, item.to.y);
      return {
        left: minX,
        top: minY,
        width: Math.max(4, Math.abs(item.to.x - item.from.x)),
        height: Math.max(4, Math.abs(item.to.y - item.from.y)),
      };
    }
    case "pen":
    case "highlighter":
    case "mosaic": {
      if (item.points.length === 0) return { left: 0, top: 0, width: 0, height: 0 };
      let minX = Infinity;
      let minY = Infinity;
      let maxX = -Infinity;
      let maxY = -Infinity;
      for (const p of item.points) {
        if (p.x < minX) minX = p.x;
        if (p.y < minY) minY = p.y;
        if (p.x > maxX) maxX = p.x;
        if (p.y > maxY) maxY = p.y;
      }
      const pad = item.kind === "mosaic" ? item.brushSize / 2 : item.strokeWidth / 2;
      return {
        left: minX - pad,
        top: minY - pad,
        width: Math.max(8, maxX - minX + pad * 2),
        height: Math.max(8, maxY - minY + pad * 2),
      };
    }
    case "text":
      return measureTextAnnotationBounds(item);
    case "step":
      return {
        left: item.x - item.radius,
        top: item.y - item.radius,
        width: item.radius * 2,
        height: item.radius * 2,
      };
  }
}

export function getAnnotationHandles(item: CanvasAnnotation): AnnotationHandle[] {
  if (item.kind === "rect" || item.kind === "ellipse") {
    const l = item.x;
    const t = item.y;
    const r = item.x + item.width;
    const b = item.y + item.height;
    const mx = item.x + item.width / 2;
    const my = item.y + item.height / 2;
    return [
      { id: "nw", x: l, y: t, cursor: "nwse-resize" },
      { id: "n", x: mx, y: t, cursor: "ns-resize" },
      { id: "ne", x: r, y: t, cursor: "nesw-resize" },
      { id: "e", x: r, y: my, cursor: "ew-resize" },
      { id: "se", x: r, y: b, cursor: "nwse-resize" },
      { id: "s", x: mx, y: b, cursor: "ns-resize" },
      { id: "sw", x: l, y: b, cursor: "nesw-resize" },
      { id: "w", x: l, y: my, cursor: "ew-resize" },
    ];
  }
  if (item.kind === "arrow" || item.kind === "line") {
    return [
      { id: "start", x: item.from.x, y: item.from.y, cursor: "grab" },
      { id: "end", x: item.to.x, y: item.to.y, cursor: "grab" },
    ];
  }
  return [];
}

function distToSegment(p: Point, a: Point, b: Point): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const lenSq = dx * dx + dy * dy;
  if (lenSq < 1e-6) return Math.hypot(p.x - a.x, p.y - a.y);
  const t = Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / lenSq));
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

export function hitTestHandle(
  item: CanvasAnnotation,
  pt: Point,
  radius = 8,
): AnnotationHandle | null {
  for (const h of getAnnotationHandles(item)) {
    if (Math.hypot(pt.x - h.x, pt.y - h.y) <= radius) {
      return h;
    }
  }
  return null;
}

export function hitTestAnnotation(
  annotations: readonly CanvasAnnotation[],
  pt: Point,
): CanvasAnnotation | null {
  for (let i = annotations.length - 1; i >= 0; i--) {
    const item = annotations[i];
    switch (item.kind) {
      case "rect": {
        const tol = Math.max(7, item.strokeWidth / 2 + 4);
        const insideOuter =
          pt.x >= item.x - tol &&
          pt.x <= item.x + item.width + tol &&
          pt.y >= item.y - tol &&
          pt.y <= item.y + item.height + tol;
        if (!insideOuter) break;
        if (item.filled) return item;
        const insideInner =
          pt.x > item.x + tol &&
          pt.x < item.x + item.width - tol &&
          pt.y > item.y + tol &&
          pt.y < item.y + item.height - tol;
        if (!insideInner) return item;
        break;
      }
      case "ellipse": {
        const rx = Math.max(1, item.width / 2);
        const ry = Math.max(1, item.height / 2);
        const cx = item.x + rx;
        const cy = item.y + ry;
        const nx = (pt.x - cx) / rx;
        const ny = (pt.y - cy) / ry;
        const d = Math.hypot(nx, ny);
        const tol = Math.max(7, item.strokeWidth / 2 + 4) / Math.min(rx, ry);
        if (item.filled ? d <= 1 + tol : Math.abs(d - 1) <= tol) {
          return item;
        }
        break;
      }
      case "arrow":
      case "line": {
        const tol = Math.max(8, item.strokeWidth / 2 + 5);
        if (distToSegment(pt, item.from, item.to) <= tol) return item;
        break;
      }
      case "pen":
      case "highlighter":
      case "mosaic": {
        const tol =
          item.kind === "mosaic"
            ? Math.max(8, item.brushSize / 2)
            : item.kind === "highlighter"
              ? Math.max(10, item.strokeWidth * 2.2)
              : Math.max(7, item.strokeWidth / 2 + 4);
        for (let j = 0; j < item.points.length; j++) {
          const a = item.points[j];
          const b = item.points[Math.min(item.points.length - 1, j + 1)];
          if (distToSegment(pt, a, b) <= tol) return item;
        }
        break;
      }
      case "text": {
        const b = measureTextAnnotationBounds(item);
        if (
          pt.x >= b.left - 4 &&
          pt.x <= b.left + b.width + 4 &&
          pt.y >= b.top - 4 &&
          pt.y <= b.top + b.height + 4
        ) {
          return item;
        }
        break;
      }
      case "step": {
        if (Math.hypot(pt.x - item.x, pt.y - item.y) <= item.radius + 4) {
          return item;
        }
        break;
      }
    }
  }
  return null;
}

export function moveAnnotation(item: CanvasAnnotation, dx: number, dy: number): CanvasAnnotation {
  switch (item.kind) {
    case "rect":
    case "ellipse":
      return { ...item, x: item.x + dx, y: item.y + dy };
    case "arrow":
    case "line":
      return {
        ...item,
        from: { x: item.from.x + dx, y: item.from.y + dy },
        to: { x: item.to.x + dx, y: item.to.y + dy },
      };
    case "pen":
    case "highlighter":
    case "mosaic":
      return {
        ...item,
        points: item.points.map((p) => ({ x: p.x + dx, y: p.y + dy })),
      };
    case "text":
    case "step":
      return { ...item, x: item.x + dx, y: item.y + dy };
  }
}

export function reshapeAnnotation(
  orig: CanvasAnnotation,
  handle: AnnotationHandleId,
  startPt: Point,
  curPt: Point,
  viewportW: number,
  viewportH: number,
  shiftKey: boolean,
): CanvasAnnotation {
  if ((orig.kind === "rect" || orig.kind === "ellipse") && handle !== "start" && handle !== "end") {
    const resized = resizeDipRect(
      { left: orig.x, top: orig.y, width: orig.width, height: orig.height },
      handle,
      curPt.x - startPt.x,
      curPt.y - startPt.y,
      viewportW,
      viewportH,
      8,
    );
    return {
      ...orig,
      x: resized.left,
      y: resized.top,
      width: resized.width,
      height: resized.height,
    };
  }
  if (orig.kind === "arrow" || orig.kind === "line") {
    if (handle === "start") {
      const nextFrom = shiftKey ? constrainPoint(orig.to, curPt, "angle") : curPt;
      return { ...orig, from: nextFrom };
    }
    if (handle === "end") {
      const nextTo = shiftKey ? constrainPoint(orig.from, curPt, "angle") : curPt;
      return { ...orig, to: nextTo };
    }
  }
  return orig;
}

function getPixelatedCanvas(
  source: HTMLImageElement | HTMLCanvasElement,
  blockSize: number,
  cache: MosaicSourceCache,
): HTMLCanvasElement {
  const key = Math.max(4, Math.round(blockSize));
  const existing = cache.pixelateByBlock.get(key);
  if (existing) return existing;

  const srcW = source instanceof HTMLImageElement ? source.naturalWidth : source.width;
  const srcH = source instanceof HTMLImageElement ? source.naturalHeight : source.height;
  const smallW = Math.max(1, Math.ceil(srcW / key));
  const smallH = Math.max(1, Math.ceil(srcH / key));

  const tiny = document.createElement("canvas");
  tiny.width = smallW;
  tiny.height = smallH;
  const tinyCtx = tiny.getContext("2d");
  if (tinyCtx) {
    tinyCtx.imageSmoothingEnabled = true;
    tinyCtx.drawImage(source, 0, 0, smallW, smallH);
  }

  const full = document.createElement("canvas");
  full.width = srcW;
  full.height = srcH;
  const fullCtx = full.getContext("2d");
  if (fullCtx) {
    fullCtx.imageSmoothingEnabled = false;
    fullCtx.drawImage(tiny, 0, 0, srcW, srcH);
  }
  cache.pixelateByBlock.set(key, full);
  return full;
}

function getBlurredCanvas(
  source: HTMLImageElement | HTMLCanvasElement,
  cache: MosaicSourceCache,
): HTMLCanvasElement {
  if (cache.blurCanvas) return cache.blurCanvas;

  const srcW = source instanceof HTMLImageElement ? source.naturalWidth : source.width;
  const srcH = source instanceof HTMLImageElement ? source.naturalHeight : source.height;
  const full = document.createElement("canvas");
  full.width = srcW;
  full.height = srcH;
  const ctx = full.getContext("2d");
  if (ctx) {
    ctx.filter = "blur(10px)";
    ctx.drawImage(source, 0, 0, srcW, srcH);
    ctx.filter = "none";
  }
  cache.blurCanvas = full;
  return full;
}

function drawSmoothStroke(ctx: CanvasRenderingContext2D, points: readonly Point[]) {
  if (points.length === 0) return;
  ctx.beginPath();
  if (points.length === 1) {
    ctx.moveTo(points[0].x, points[0].y);
    ctx.lineTo(points[0].x + 0.01, points[0].y + 0.01);
  } else {
    ctx.moveTo(points[0].x, points[0].y);
    for (let i = 1; i < points.length - 1; i++) {
      const midX = (points[i].x + points[i + 1].x) / 2;
      const midY = (points[i].y + points[i + 1].y) / 2;
      ctx.quadraticCurveTo(points[i].x, points[i].y, midX, midY);
    }
    const last = points[points.length - 1];
    ctx.lineTo(last.x, last.y);
  }
  ctx.stroke();
}

function drawArrow(ctx: CanvasRenderingContext2D, item: ArrowAnnotation) {
  const { from, to, color, strokeWidth } = item;
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const len = Math.hypot(dx, dy);
  if (len < 2) return;

  const angle = Math.atan2(dy, dx);
  const headLen = Math.min(len * 0.45, Math.max(12, strokeWidth * 4.2));
  const headWidth = headLen * 0.62;
  const shaftEndX = to.x - Math.cos(angle) * (headLen * 0.72);
  const shaftEndY = to.y - Math.sin(angle) * (headLen * 0.72);

  ctx.save();
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  ctx.lineWidth = strokeWidth;
  ctx.lineCap = "round";

  ctx.beginPath();
  ctx.moveTo(from.x, from.y);
  ctx.lineTo(shaftEndX, shaftEndY);
  ctx.stroke();

  const perpX = -Math.sin(angle);
  const perpY = Math.cos(angle);
  const baseX = to.x - Math.cos(angle) * headLen;
  const baseY = to.y - Math.sin(angle) * headLen;

  ctx.beginPath();
  ctx.moveTo(to.x, to.y);
  ctx.lineTo(baseX + perpX * (headWidth / 2), baseY + perpY * (headWidth / 2));
  ctx.lineTo(shaftEndX, shaftEndY);
  ctx.lineTo(baseX - perpX * (headWidth / 2), baseY - perpY * (headWidth / 2));
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export interface RenderContextInfo {
  sourceImage: HTMLImageElement | HTMLCanvasElement | null;
  sourceOrigin?: Point;
  scaleX: number;
  scaleY: number;
  mosaicCache: MosaicSourceCache;
}

export function renderAnnotation(
  ctx: CanvasRenderingContext2D,
  item: CanvasAnnotation,
  info: RenderContextInfo,
) {
  ctx.save();
  switch (item.kind) {
    case "rect": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.lineJoin = "round";
      if (item.filled) {
        ctx.fillStyle = item.color;
        ctx.globalAlpha = 0.2;
        ctx.fillRect(item.x, item.y, item.width, item.height);
        ctx.globalAlpha = 1;
      }
      ctx.strokeRect(item.x, item.y, item.width, item.height);
      break;
    }
    case "ellipse": {
      const cx = item.x + item.width / 2;
      const cy = item.y + item.height / 2;
      const rx = Math.abs(item.width) / 2;
      const ry = Math.abs(item.height) / 2;
      if (rx > 0.5 && ry > 0.5) {
        ctx.beginPath();
        ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2);
        if (item.filled) {
          ctx.fillStyle = item.color;
          ctx.globalAlpha = 0.2;
          ctx.fill();
          ctx.globalAlpha = 1;
        }
        ctx.strokeStyle = item.color;
        ctx.lineWidth = item.strokeWidth;
        ctx.stroke();
      }
      break;
    }
    case "line": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(item.from.x, item.from.y);
      ctx.lineTo(item.to.x, item.to.y);
      ctx.stroke();
      break;
    }
    case "arrow": {
      drawArrow(ctx, item);
      break;
    }
    case "pen": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      drawSmoothStroke(ctx, item.points);
      break;
    }
    case "highlighter": {
      ctx.strokeStyle = item.color;
      ctx.globalAlpha = 0.36;
      ctx.lineWidth = Math.max(14, item.strokeWidth * 4.5);
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      drawSmoothStroke(ctx, item.points);
      break;
    }
    case "mosaic": {
      if (item.points.length === 0) break;
      if (info.sourceImage) {
        const effectCanvas =
          item.mode === "blur"
            ? getBlurredCanvas(info.sourceImage, info.mosaicCache)
            : getPixelatedCanvas(
                info.sourceImage,
                Math.max(4, Math.round(item.blockSize * info.scaleX)),
                info.mosaicCache,
              );
        const pattern = ctx.createPattern(effectCanvas, "no-repeat");
        if (pattern) {
          if (typeof DOMMatrix !== "undefined" && typeof pattern.setTransform === "function") {
            const ox = info.sourceOrigin?.x ?? 0;
            const oy = info.sourceOrigin?.y ?? 0;
            pattern.setTransform(
              new DOMMatrix().translate(ox, oy).scale(1 / info.scaleX, 1 / info.scaleY),
            );
          }
          ctx.strokeStyle = pattern;
          ctx.lineWidth = item.brushSize;
          ctx.lineCap = "round";
          ctx.lineJoin = "round";
          drawSmoothStroke(ctx, item.points);
        }
      } else {
        ctx.strokeStyle = "rgba(120, 120, 130, 0.85)";
        ctx.lineWidth = item.brushSize;
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        drawSmoothStroke(ctx, item.points);
      }
      break;
    }
    case "text": {
      if (!item.text.trim()) break;
      const weight = item.fontWeight ?? 400;
      ctx.font = `${weight} ${item.fontSize}px ${TEXT_FONT_FAMILY}`;
      const lineHeight = textLineHeight(item.fontSize);
      const baselineOffset = getCssBaselineOffset(item.fontSize, weight);
      ctx.textBaseline = "alphabetic";
      ctx.fillStyle = item.color;
      const lines = item.text.split("\n");
      lines.forEach((line, idx) => {
        ctx.fillText(line, item.x, item.y + idx * lineHeight + baselineOffset);
      });
      break;
    }
    case "step": {
      const r = item.radius;
      ctx.beginPath();
      ctx.arc(item.x, item.y, r, 0, Math.PI * 2);
      ctx.fillStyle = item.color;
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = "#FFFFFF";
      ctx.stroke();

      ctx.fillStyle = "#FFFFFF";
      ctx.font = `700 ${Math.round(r * 1.1)}px system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(String(item.number), item.x, item.y + 0.5);
      break;
    }
  }
  ctx.restore();
}

export function renderAnnotationsToCanvas(
  canvas: HTMLCanvasElement,
  viewportW: number,
  viewportH: number,
  dpr: number,
  clipRect: DipRect | null,
  annotations: readonly CanvasAnnotation[],
  draft: CanvasAnnotation | null,
  info: RenderContextInfo,
) {
  const targetW = Math.max(1, Math.round(viewportW * dpr));
  const targetH = Math.max(1, Math.round(viewportH * dpr));
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, viewportW, viewportH);

  if (clipRect) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(clipRect.left, clipRect.top, clipRect.width, clipRect.height);
    ctx.clip();
  }

  for (const item of annotations) {
    renderAnnotation(ctx, item, info);
  }
  if (draft) {
    renderAnnotation(ctx, draft, info);
  }

  if (clipRect) {
    ctx.restore();
  }
}

export async function composeRegionPng(
  regionImage: HTMLImageElement | HTMLCanvasElement,
  rect: DipRect,
  annotations: readonly CanvasAnnotation[],
  mosaicCache: MosaicSourceCache,
): Promise<{ bytes: Uint8Array; width: number; height: number; dataUrl: string }> {
  const rawWidth =
    regionImage instanceof HTMLImageElement ? regionImage.naturalWidth : regionImage.width;
  const rawHeight =
    regionImage instanceof HTMLImageElement ? regionImage.naturalHeight : regionImage.height;
  const width = Math.max(1, rawWidth);
  const height = Math.max(1, rawHeight);
  const scaleX = width / Math.max(1, rect.width);
  const scaleY = height / Math.max(1, rect.height);

  const out = document.createElement("canvas");
  out.width = width;
  out.height = height;
  const ctx = out.getContext("2d");
  if (!ctx) {
    throw new Error("无法创建绘图上下文");
  }

  ctx.drawImage(regionImage, 0, 0, width, height);

  ctx.save();
  ctx.scale(scaleX, scaleY);
  ctx.translate(-rect.left, -rect.top);
  const info: RenderContextInfo = {
    sourceImage: regionImage,
    sourceOrigin: { x: rect.left, y: rect.top },
    scaleX,
    scaleY,
    mosaicCache,
  };
  for (const item of annotations) {
    renderAnnotation(ctx, item, info);
  }
  ctx.restore();

  const blob = await new Promise<Blob>((resolve, reject) => {
    out.toBlob((b) => (b ? resolve(b) : reject(new Error("生成 PNG 失败"))), "image/png");
  });
  const [bytes, dataUrl] = await Promise.all([
    blob.arrayBuffer().then((buf) => new Uint8Array(buf)),
    new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
      reader.onerror = () => reject(new Error("生成 DataURL 失败"));
      reader.readAsDataURL(blob);
    }),
  ]);
  return { bytes, width, height, dataUrl };
}

/**
 * Vertically stitch a continuation scroll-capture image onto the bottom of an existing image,
 * automatically detecting and removing overlapping rows between the two passes.
 */
export async function stitchVerticalImages(
  topImage: HTMLImageElement,
  bottomImage: HTMLImageElement,
): Promise<{ bytes: Uint8Array; width: number; height: number; dataUrl: string }> {
  const width = Math.min(topImage.naturalWidth, bottomImage.naturalWidth);
  const topH = topImage.naturalHeight;
  const botH = bottomImage.naturalHeight;

  // Detect overlap between bottom band of topImage and top band of bottomImage
  const maxOverlap = Math.min(topH, botH, Math.round(botH * 0.85));
  const bandH = Math.min(32, Math.floor(maxOverlap / 2));
  let overlap = 0;

  if (bandH >= 8 && width >= 16) {
    const sampleW = Math.min(128, width);
    const cTop = document.createElement("canvas");
    cTop.width = sampleW;
    cTop.height = maxOverlap;
    const ctxTop = cTop.getContext("2d", { willReadFrequently: true });

    const cBot = document.createElement("canvas");
    cBot.width = sampleW;
    cBot.height = maxOverlap;
    const ctxBot = cBot.getContext("2d", { willReadFrequently: true });

    if (ctxTop && ctxBot) {
      ctxTop.drawImage(
        topImage,
        0,
        topH - maxOverlap,
        width,
        maxOverlap,
        0,
        0,
        sampleW,
        maxOverlap,
      );
      ctxBot.drawImage(bottomImage, 0, 0, width, maxOverlap, 0, 0, sampleW, maxOverlap);
      const dTop = ctxTop.getImageData(0, 0, sampleW, maxOverlap).data;
      const dBot = ctxBot.getImageData(0, 0, sampleW, maxOverlap).data;

      let bestDiff = Infinity;
      let bestOverlap = 0;
      const stride = sampleW * 4;
      for (let cand = bandH; cand <= maxOverlap; cand += 2) {
        let diff = 0;
        let samples = 0;
        const topStart = maxOverlap - cand;
        for (let r = 0; r < bandH; r += 2) {
          const offA = (topStart + r) * stride;
          const offB = r * stride;
          for (let x = 0; x < stride; x += 16) {
            diff +=
              Math.abs(dTop[offA + x] - dBot[offB + x]) +
              Math.abs(dTop[offA + x + 1] - dBot[offB + x + 1]) +
              Math.abs(dTop[offA + x + 2] - dBot[offB + x + 2]);
            samples += 3;
          }
        }
        const mean = diff / Math.max(1, samples);
        if (mean < bestDiff) {
          bestDiff = mean;
          bestOverlap = cand;
        }
      }
      if (bestDiff < 12) {
        overlap = bestOverlap;
      }
    }
  }

  const outH = Math.max(topH, topH + botH - overlap);
  const out = document.createElement("canvas");
  out.width = width;
  out.height = outH;
  const ctx = out.getContext("2d");
  if (!ctx) throw new Error("无法创建拼接画布");

  ctx.drawImage(topImage, 0, 0, width, topH, 0, 0, width, topH);
  if (botH > overlap) {
    ctx.drawImage(bottomImage, 0, overlap, width, botH - overlap, 0, topH, width, botH - overlap);
  }

  const blob = await new Promise<Blob>((resolve, reject) => {
    out.toBlob((b) => (b ? resolve(b) : reject(new Error("生成长图 PNG 失败"))), "image/png");
  });
  const [bytes, dataUrl] = await Promise.all([
    blob.arrayBuffer().then((buf) => new Uint8Array(buf)),
    new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
      reader.onerror = () => reject(new Error("生成 DataURL 失败"));
      reader.readAsDataURL(blob);
    }),
  ]);
  return { bytes, width, height: outH, dataUrl };
}
