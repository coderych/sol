import type { CaptureSource, DisplayInfo } from "@sol/sdk";

export const HUD_W = 252;
export const HUD_H = 50;

export function controlBounds({ bounds, workArea }: Pick<DisplayInfo, "bounds" | "workArea">) {
  const x = workArea.x - bounds.x;
  const y = workArea.y - bounds.y;
  return {
    left: x + 12,
    top: y + 12,
    right: x + workArea.width - 12,
    bottom: y + workArea.height - 12,
  };
}

type Area = ReturnType<typeof controlBounds>;

export function toolbarPosition(
  area: Area,
  rect: { left: number; top: number; width: number; height: number },
) {
  const below = rect.top + rect.height + 10;
  const above = rect.top - 44 - 10;
  const limit = area.bottom - 44;
  const top = below <= limit ? below : above >= area.top ? above : limit;
  return {
    top: Math.max(area.top, Math.min(limit, top)),
    right: Math.min(area.right, rect.left + rect.width),
  };
}

export function clampHud(area: Area, x: number, y: number) {
  return {
    x: Math.max(area.left, Math.min(area.right - HUD_W, x)),
    y: Math.max(area.top, Math.min(area.bottom - HUD_H, y)),
  };
}

export function findDisplayAtPoint<
  T extends Pick<DisplayInfo, "id" | "primary" | "bounds" | "scaleFactor">,
>(displays: readonly T[], point: { x: number; y: number } | null): T | null {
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

export interface SnapRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export function isSameSnapRect(a: SnapRect | null, b: SnapRect | null, eps = 0.5): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    Math.abs(a.left - b.left) <= eps &&
    Math.abs(a.top - b.top) <= eps &&
    Math.abs(a.width - b.width) <= eps &&
    Math.abs(a.height - b.height) <= eps
  );
}

export function interpolateSnapRect(from: SnapRect, to: SnapRect, progress: number): SnapRect {
  const clamped = Math.max(0, Math.min(1, progress));
  const eased = 1 - (1 - clamped) ** 3;
  return {
    left: from.left + (to.left - from.left) * eased,
    top: from.top + (to.top - from.top) * eased,
    width: from.width + (to.width - from.width) * eased,
    height: from.height + (to.height - from.height) * eased,
  };
}

export function matchDisplaySource<T extends Pick<CaptureSource, "id" | "kind" | "bounds">>(
  display: Pick<DisplayInfo, "bounds" | "scaleFactor">,
  sources: readonly T[],
  physicalBounds?: { x: number; y: number; width: number; height: number } | null,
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
