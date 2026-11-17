import type { CaptureSelectionRequest, CaptureSource, Point, Rect } from "@sol/core";
export interface PickerSetup {
  mode: CaptureSelectionRequest["mode"];
  display: CaptureSource;
  sources: CaptureSource[];
  english: boolean;
  preview?: string;
}
export function imageViewport(bounds: Rect, viewport: { width: number; height: number }) {
  const scale = Math.min(viewport.width / bounds.width, viewport.height / bounds.height);
  const width = bounds.width * scale;
  const height = bounds.height * scale;
  return { x: (viewport.width - width) / 2, y: (viewport.height - height) / 2, width, height };
}
export function physicalPoint(
  bounds: Rect,
  point: Point,
  viewport: { width: number; height: number },
): Point {
  return {
    x:
      bounds.x +
      Math.max(0, Math.min(bounds.width, Math.floor((point.x * bounds.width) / viewport.width))),
    y:
      bounds.y +
      Math.max(0, Math.min(bounds.height, Math.floor((point.y * bounds.height) / viewport.height))),
  };
}
export function draggedRegion(start: Point, end: Point): Rect | null {
  const width = Math.abs(end.x - start.x);
  const height = Math.abs(end.y - start.y);
  return width && height
    ? { x: Math.min(start.x, end.x), y: Math.min(start.y, end.y), width, height }
    : null;
}
export function intersects(rect: Rect, bounds: Rect): boolean {
  return (
    rect.x < bounds.x + bounds.width &&
    rect.y < bounds.y + bounds.height &&
    rect.x + rect.width > bounds.x &&
    rect.y + rect.height > bounds.y
  );
}
export function moveRegion(rect: Rect, bounds: Rect, x: number, y: number, resize: boolean): Rect {
  if (resize)
    return {
      ...rect,
      width: Math.max(1, Math.min(bounds.x + bounds.width - rect.x, rect.width + x)),
      height: Math.max(1, Math.min(bounds.y + bounds.height - rect.y, rect.height + y)),
    };
  return {
    ...rect,
    x: Math.max(bounds.x, Math.min(bounds.x + bounds.width - rect.width, rect.x + x)),
    y: Math.max(bounds.y, Math.min(bounds.y + bounds.height - rect.height, rect.y + y)),
  };
}
