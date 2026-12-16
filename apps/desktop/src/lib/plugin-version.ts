export function versionParts(value: string): number[] {
  const core = value.split("+")[0]!.split("-")[0]!;
  return core.split(".").map((part) => Number.parseInt(part, 10) || 0);
}

function prereleaseParts(value: string): string[] {
  const withoutBuild = value.split("+")[0]!;
  const dash = withoutBuild.indexOf("-");
  if (dash < 0) return [];
  const rest = withoutBuild.slice(dash + 1);
  return rest ? rest.split(".") : [];
}

function comparePrerelease(left: string[], right: string[]): number {
  if (left.length === 0 && right.length === 0) return 0;
  if (left.length === 0) return 1;
  if (right.length === 0) return -1;
  const len = Math.max(left.length, right.length);
  for (let i = 0; i < len; i++) {
    const a = left[i];
    const b = right[i];
    if (a === undefined) return -1;
    if (b === undefined) return 1;
    const aNum = /^\d+$/.test(a);
    const bNum = /^\d+$/.test(b);
    if (aNum && bNum) {
      const diff = Number.parseInt(a, 10) - Number.parseInt(b, 10);
      if (diff !== 0) return diff < 0 ? -1 : 1;
    } else if (aNum !== bNum) {
      return aNum ? -1 : 1;
    } else if (a !== b) {
      return a < b ? -1 : 1;
    }
  }
  return 0;
}

export function compareVersions(left: string, right: string): number {
  const next = versionParts(left);
  const active = versionParts(right);
  for (let index = 0; index < Math.max(next.length, active.length); index++) {
    const a = next[index] ?? 0;
    const b = active[index] ?? 0;
    if (a !== b) return a < b ? -1 : 1;
  }
  return comparePrerelease(prereleaseParts(left), prereleaseParts(right));
}

export function isNewerVersion(offer: string, current: string): boolean {
  return compareVersions(offer, current) > 0;
}
