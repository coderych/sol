import type { NetworkInterface } from "@sol/sdk";

export type AddressFamily = "ipv4" | "ipv6" | "any";
export type AddressScope = "global" | "private" | "any";

export interface IpOptions {
  family: AddressFamily;
  scope: AddressScope;
}

export interface PickedAddress {
  address: string;
  family: "ipv4" | "ipv6";
  scope: "global" | "private";
  interfaceName: string;
}

const FAMILY = new Set(["ipv4", "ipv6", "any"]);
const SCOPE = new Set(["global", "private", "any"]);

export function normalizeOptions(value: { family?: unknown; scope?: unknown }): IpOptions {
  return {
    family: FAMILY.has(String(value.family)) ? (value.family as AddressFamily) : "ipv4",
    scope: SCOPE.has(String(value.scope)) ? (value.scope as AddressScope) : "any",
  };
}

export function parseQueryOptions(query: string, base: IpOptions): IpOptions {
  const text = query.trim().toLowerCase();
  const family = /\bipv6\b|\bv6\b/.test(text)
    ? "ipv6"
    : /\bipv4\b|\bv4\b/.test(text)
      ? "ipv4"
      : base.family;
  const scope = /\bglobal\b|公网/.test(text)
    ? "global"
    : /\bprivate\b|内网|私有/.test(text)
      ? "private"
      : base.scope;
  return { family, scope };
}

function rank(address: PickedAddress): number {
  const scope = address.scope === "private" ? 0 : 1;
  const family = address.family === "ipv4" ? 0 : 1;
  return scope * 2 + family;
}

export function pickAddress(
  interfaces: NetworkInterface[],
  options: IpOptions,
): PickedAddress | null {
  const candidates: PickedAddress[] = [];
  for (const item of interfaces) {
    if (!item.up || item.loopback) continue;
    for (const entry of item.addresses) {
      if (entry.scope === "loopback" || entry.scope === "link-local") continue;
      if (entry.family !== "ipv4" && entry.family !== "ipv6") continue;
      if (options.family !== "any" && entry.family !== options.family) continue;
      if (options.scope !== "any" && entry.scope !== options.scope) continue;
      if (entry.scope !== "global" && entry.scope !== "private") continue;
      candidates.push({
        address: entry.address,
        family: entry.family,
        scope: entry.scope,
        interfaceName: item.name,
      });
    }
  }
  candidates.sort((left, right) => rank(left) - rank(right));
  return candidates[0] ?? null;
}
