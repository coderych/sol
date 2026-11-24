import { describe, expect, it } from "vite-plus/test";
import type { NetworkInterface } from "@sol/sdk";
import { normalizeOptions, parseQueryOptions, pickAddress } from "../address.js";

const interfaces: NetworkInterface[] = [
  {
    id: "loop",
    name: "Loopback",
    up: true,
    loopback: true,
    addresses: [{ address: "127.0.0.1", family: "ipv4", scope: "loopback" }],
  },
  {
    id: "wifi",
    name: "Wi-Fi",
    up: true,
    loopback: false,
    addresses: [
      { address: "fe80::1", family: "ipv6", scope: "link-local" },
      { address: "10.0.0.8", family: "ipv4", scope: "private" },
      { address: "2001:db8::8", family: "ipv6", scope: "global" },
    ],
  },
  {
    id: "eth",
    name: "Ethernet",
    up: true,
    loopback: false,
    addresses: [{ address: "203.0.113.9", family: "ipv4", scope: "global" }],
  },
  {
    id: "down",
    name: "VPN",
    up: false,
    loopback: false,
    addresses: [{ address: "192.168.9.2", family: "ipv4", scope: "private" }],
  },
];

describe("ip address selection", () => {
  it("prefers a private IPv4 by default and skips loopback or down interfaces", () => {
    expect(pickAddress(interfaces, { family: "ipv4", scope: "any" })).toEqual({
      address: "10.0.0.8",
      family: "ipv4",
      scope: "private",
      interfaceName: "Wi-Fi",
    });
  });

  it("honors family and scope filters", () => {
    expect(pickAddress(interfaces, { family: "ipv4", scope: "global" })?.address).toBe(
      "203.0.113.9",
    );
    expect(pickAddress(interfaces, { family: "ipv6", scope: "any" })?.address).toBe("2001:db8::8");
    expect(pickAddress(interfaces, { family: "ipv6", scope: "private" })).toBeNull();
  });

  it("returns null when no address qualifies", () => {
    expect(pickAddress([], { family: "ipv4", scope: "any" })).toBeNull();
    expect(pickAddress(interfaces, { family: "any", scope: "global" })?.family).toBe("ipv4");
  });

  it("parses query overrides for family and scope", () => {
    const base = { family: "ipv4" as const, scope: "any" as const };
    expect(parseQueryOptions("ip v6", base)).toEqual({ family: "ipv6", scope: "any" });
    expect(parseQueryOptions("ip 公网", base)).toEqual({ family: "ipv4", scope: "global" });
    expect(parseQueryOptions("ip 内网 v4", base)).toEqual({ family: "ipv4", scope: "private" });
    expect(parseQueryOptions("ip", { family: "ipv6", scope: "private" })).toEqual({
      family: "ipv6",
      scope: "private",
    });
  });

  it("normalizes invalid stored settings", () => {
    expect(normalizeOptions({ family: "bogus", scope: 42 })).toEqual({
      family: "ipv4",
      scope: "any",
    });
    expect(normalizeOptions({ family: "ipv6", scope: "global" })).toEqual({
      family: "ipv6",
      scope: "global",
    });
  });
});
