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
  area: DipRect = { left: 0, top: 0, width: viewportW, height: viewportH },
): ToolbarLayout {
  const margin = 10;
  const gap = 8;
  const minTop = area.top + margin;
  const bottom = Math.min(viewportH, area.top + area.height) - margin;
  const right = Math.min(viewportW, area.left + area.width) - margin;
  // Align right edge of toolbar with right edge of selection, clamped to viewport
  const left = Math.max(area.left + margin, Math.min(right, rect.left + rect.width) - toolbarW);

  const belowTop = Math.max(minTop, rect.top + rect.height + gap);
  const aboveTop = Math.min(bottom, rect.top - gap) - toolbarH;

  if (belowTop + toolbarH + subBarH + gap <= bottom) {
    return { left, top: belowTop, subBarAbove: false };
  }
  if (belowTop + toolbarH <= bottom) {
    return { left, top: belowTop, subBarAbove: true };
  }
  if (aboveTop >= minTop) {
    return { left, top: aboveTop, subBarAbove: aboveTop - subBarH - gap >= minTop };
  }
  // Fallback: place inside the bottom of the selection (or viewport bottom)
  const insideTop = Math.max(
    minTop,
    Math.min(bottom - toolbarH, rect.top + rect.height - toolbarH - margin),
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

export interface RectBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface DisplayLike {
  id: string;
  primary: boolean;
  bounds: RectBounds;
  scaleFactor: number;
}

export interface CaptureSourceLike {
  id: string;
  kind: "display" | "window";
  name: string;
  bounds: RectBounds;
  contentBounds?: RectBounds;
}

export function findDisplayAtPoint<T extends DisplayLike>(
  displays: readonly T[],
  point: Point | null,
): T | null {
  if (!displays.length) return null;
  if (point) {
    const exact = displays.find(
      (d) =>
        point.x >= d.bounds.x &&
        point.x < d.bounds.x + d.bounds.width &&
        point.y >= d.bounds.y &&
        point.y < d.bounds.y + d.bounds.height,
    );
    if (exact) return exact;
    let nearest = displays[0];
    let best = Number.POSITIVE_INFINITY;
    for (const d of displays) {
      const dx =
        point.x < d.bounds.x
          ? d.bounds.x - point.x
          : point.x > d.bounds.x + d.bounds.width
            ? point.x - (d.bounds.x + d.bounds.width)
            : 0;
      const dy =
        point.y < d.bounds.y
          ? d.bounds.y - point.y
          : point.y > d.bounds.y + d.bounds.height
            ? point.y - (d.bounds.y + d.bounds.height)
            : 0;
      const dist = dx * dx + dy * dy;
      if (dist < best) {
        best = dist;
        nearest = d;
      }
    }
    return nearest;
  }
  return displays.find((d) => d.primary) ?? displays[0];
}

export function matchDisplaySource<T extends CaptureSourceLike>(
  display: DisplayLike,
  sources: readonly T[],
  physicalBounds?: RectBounds | null,
): T | null {
  const displaySources = sources.filter((item) => item.kind === "display");
  if (!displaySources.length) return null;
  const s = display.scaleFactor || 1;
  const target = physicalBounds ?? {
    x: Math.round(display.bounds.x * s),
    y: Math.round(display.bounds.y * s),
    width: Math.round(display.bounds.width * s),
    height: Math.round(display.bounds.height * s),
  };
  return (
    displaySources.find(
      (item) =>
        Math.abs(item.bounds.x - target.x) <= 4 &&
        Math.abs(item.bounds.y - target.y) <= 4 &&
        Math.abs(item.bounds.width - target.width) <= 4 &&
        Math.abs(item.bounds.height - target.height) <= 4,
    ) ??
    displaySources.find(
      (item) => Math.abs(item.bounds.x - target.x) <= 4 && Math.abs(item.bounds.y - target.y) <= 4,
    ) ??
    displaySources[0]
  );
}

export function isSameDipRect(a: DipRect | null, b: DipRect | null, eps = 0.5): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    Math.abs(a.left - b.left) <= eps &&
    Math.abs(a.top - b.top) <= eps &&
    Math.abs(a.width - b.width) <= eps &&
    Math.abs(a.height - b.height) <= eps
  );
}

export function interpolateDipRect(from: DipRect, to: DipRect, progress: number): DipRect {
  const clamped = Math.max(0, Math.min(1, progress));
  const eased = 1 - (1 - clamped) ** 3;
  return {
    left: from.left + (to.left - from.left) * eased,
    top: from.top + (to.top - from.top) * eased,
    width: from.width + (to.width - from.width) * eased,
    height: from.height + (to.height - from.height) * eased,
  };
}

export function buildSnapWindows(
  display: DisplayLike,
  displaySource: CaptureSourceLike,
  sources: readonly CaptureSourceLike[],
  excludeNames: readonly string[],
  minSize = 24,
): SnapWindow[] {
  const s = display.scaleFactor || 1;
  const dispPhysX = displaySource.bounds.x;
  const dispPhysY = displaySource.bounds.y;
  const dispPhysW = displaySource.bounds.width;
  const dispPhysH = displaySource.bounds.height;
  const wins: SnapWindow[] = [];
  for (const item of sources) {
    if (item.kind !== "window") continue;
    if (excludeNames.includes(item.name)) continue;
    if (item.contentBounds) {
      const cx1 = Math.max(dispPhysX, item.contentBounds.x);
      const cy1 = Math.max(dispPhysY, item.contentBounds.y);
      const cx2 = Math.min(dispPhysX + dispPhysW, item.contentBounds.x + item.contentBounds.width);
      const cy2 = Math.min(dispPhysY + dispPhysH, item.contentBounds.y + item.contentBounds.height);
      const cpw = cx2 - cx1;
      const cph = cy2 - cy1;
      if (cpw >= minSize && cph >= minSize) {
        wins.push({
          id: `${item.id}:content`,
          title: item.name,
          left: (cx1 - dispPhysX) / s,
          top: (cy1 - dispPhysY) / s,
          width: cpw / s,
          height: cph / s,
        });
      }
    }
    const rx1 = Math.max(dispPhysX, item.bounds.x);
    const ry1 = Math.max(dispPhysY, item.bounds.y);
    const rx2 = Math.min(dispPhysX + dispPhysW, item.bounds.x + item.bounds.width);
    const ry2 = Math.min(dispPhysY + dispPhysH, item.bounds.y + item.bounds.height);
    const pw = rx2 - rx1;
    const ph = ry2 - ry1;
    if (pw < minSize || ph < minSize) continue;
    wins.push({
      id: item.id,
      title: item.name,
      left: (rx1 - dispPhysX) / s,
      top: (ry1 - dispPhysY) / s,
      width: pw / s,
      height: ph / s,
    });
  }
  // macOS ScreenCaptureKit 会排除桌面层窗口；在窗口列表最底层兜底当前显示器桌面，
  // 悬停空白桌面时自动吸附整屏，并允许单击快速选定桌面。
  const dispW = dispPhysW / s;
  const dispH = dispPhysH / s;
  const hasFullDisplay = wins.some(
    (item) =>
      Math.abs(item.left) <= 1 &&
      Math.abs(item.top) <= 1 &&
      Math.abs(item.width - dispW) <= 1 &&
      Math.abs(item.height - dispH) <= 1,
  );
  if (!hasFullDisplay && dispW >= minSize && dispH >= minSize) {
    wins.push({
      id: `${displaySource.id}:desktop`,
      title: "桌面",
      left: 0,
      top: 0,
      width: dispW,
      height: dispH,
    });
  }
  return wins;
}
