export function versionParts(value: string): number[] {
  return value
    .split("-")[0]!
    .split(".")
    .map((part) => Number.parseInt(part, 10) || 0);
}

export function compareVersions(left: string, right: string): number {
  const next = versionParts(left);
  const active = versionParts(right);
  for (let index = 0; index < Math.max(next.length, active.length); index++) {
    const a = next[index] ?? 0;
    const b = active[index] ?? 0;
    if (a !== b) return a < b ? -1 : 1;
  }
  return 0;
}

export function isNewerVersion(offer: string, current: string): boolean {
  return compareVersions(offer, current) > 0;
}
