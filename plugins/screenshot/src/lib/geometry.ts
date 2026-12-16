export interface DipRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

export interface SnapWindow extends DipRect {
  id: string;
  title: string;
}

export type ResizeDir = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

export function clampDipRect(
  rect: DipRect,
  viewportW: number,
  viewportH: number,
  minSize = 12,
): DipRect {
  const w = Math.max(minSize, Math.min(viewportW, rect.width));
  const h = Math.max(minSize, Math.min(viewportH, rect.height));
  const left = Math.max(0, Math.min(viewportW - w, rect.left));
  const top = Math.max(0, Math.min(viewportH - h, rect.top));
  return { left, top, width: w, height: h };
}

export function normalizeDragRect(start: Point, end: Point): DipRect {
  return {
    left: Math.min(start.x, end.x),
    top: Math.min(start.y, end.y),
    width: Math.abs(end.x - start.x),
    height: Math.abs(end.y - start.y),
  };
}

export function resizeDipRect(
  orig: DipRect,
  dir: ResizeDir,
  dx: number,
  dy: number,
  viewportW: number,
  viewportH: number,
  minSize = 12,
): DipRect {
  const next = { ...orig };
  if (dir.includes("e")) {
    next.width = Math.max(minSize, Math.min(viewportW - orig.left, orig.width + dx));
  }
  if (dir.includes("s")) {
    next.height = Math.max(minSize, Math.min(viewportH - orig.top, orig.height + dy));
  }
  if (dir.includes("w")) {
    const right = orig.left + orig.width;
    const left = Math.min(right - minSize, Math.max(0, orig.left + dx));
    next.left = left;
    next.width = right - left;
  }
  if (dir.includes("n")) {
    const bottom = orig.top + orig.height;
    const top = Math.min(bottom - minSize, Math.max(0, orig.top + dy));
    next.top = top;
    next.height = bottom - top;
  }
  return clampDipRect(next, viewportW, viewportH, minSize);
}

/**
 * Find the topmost snapped window under (x, y).
 * `windows` preserves OS z-order (front-to-back).
 */
export function findSnapWindowAt(
  windows: readonly SnapWindow[],
  x: number,
  y: number,
): SnapWindow | null {
  for (const w of windows) {
    if (x >= w.left && x <= w.left + w.width && y >= w.top && y <= w.top + w.height) {
      return w;
    }
  }
  return null;
}

/**
 * Constrain a second point relative to start when Shift is held:
 * - "box": square aspect ratio (for rect/ellipse)
 * - "angle": snap to nearest 45° increment (for line/arrow)
 */
export function constrainPoint(start: Point, end: Point, mode: "box" | "angle"): Point {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  if (mode === "box") {
    const side = Math.max(Math.abs(dx), Math.abs(dy));
    return {
      x: start.x + (dx >= 0 ? side : -side),
      y: start.y + (dy >= 0 ? side : -side),
    };
  }
  const len = Math.hypot(dx, dy);
  if (len < 1e-3) return end;
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  return {
    x: start.x + Math.cos(angle) * len,
    y: start.y + Math.sin(angle) * len,
  };
}

export interface ToolbarLayout {
  left: number;
  top: number;
  subBarAbove: boolean;
}

/**
 * Compute floating toolbar position around the selection rect,
 * matching WeChat / Xiaowang behavior: right-aligned to selection bottom,
 * flipping above selection or inside bottom when near viewport edges.
 */
export function computeToolbarLayout(
  rect: DipRect,
  viewportW: number,
  viewportH: number,
  toolbarW: number,
  toolbarH = 44,
  subBarH = 40,
): ToolbarLayout {
  const margin = 10;
  const gap = 8;
  const clampedW = Math.min(toolbarW, viewportW - margin * 2);
  // Align right edge of toolbar with right edge of selection, clamped to viewport
  const preferredLeft = rect.left + rect.width - clampedW;
  const left = Math.max(margin, Math.min(viewportW - clampedW - margin, preferredLeft));

  const belowTop = rect.top + rect.height + gap;
  const aboveTop = rect.top - toolbarH - gap;

  if (belowTop + toolbarH + subBarH + gap <= viewportH - margin) {
    return { left, top: belowTop, subBarAbove: false };
  }
  if (belowTop + toolbarH <= viewportH - margin) {
    return { left, top: belowTop, subBarAbove: true };
  }
  if (aboveTop >= margin) {
    return { left, top: aboveTop, subBarAbove: aboveTop - subBarH - gap >= margin };
  }
  // Fallback: place inside the bottom of the selection (or viewport bottom)
  const insideTop = Math.max(
    margin,
    Math.min(viewportH - toolbarH - margin, rect.top + rect.height - toolbarH - margin),
  );
  return { left, top: insideTop, subBarAbove: true };
}

export function toPhysicalRect(
  rect: DipRect,
  scaleX: number,
  scaleY: number,
  maxPhysW: number,
  maxPhysH: number,
): { x: number; y: number; width: number; height: number } {
  const x = Math.max(0, Math.min(maxPhysW - 1, Math.round(rect.left * scaleX)));
  const y = Math.max(0, Math.min(maxPhysH - 1, Math.round(rect.top * scaleY)));
  const width = Math.max(1, Math.min(maxPhysW - x, Math.round(rect.width * scaleX)));
  const height = Math.max(1, Math.min(maxPhysH - y, Math.round(rect.height * scaleY)));
  return { x, y, width, height };
}

export function rgbToHex(r: number, g: number, b: number): string {
  const toHex = (n: number) =>
    Math.max(0, Math.min(255, Math.round(n)))
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`.toUpperCase();
}
