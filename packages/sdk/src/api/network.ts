import type { CallOptions, NetworkInterface, LocalIpOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface NetworkAPI {
  interfaces(options?: CallOptions): Promise<NetworkInterface[]>;
  getLocalIp(selection?: LocalIpOptions, options?: CallOptions): Promise<string>;
}

export const network: NetworkAPI = {
  interfaces: (options) => call("network.interfaces", {}, options),
  getLocalIp: (selection, options) =>
    call("network.getLocalIp", { selection: selection ?? {} }, options),
};
