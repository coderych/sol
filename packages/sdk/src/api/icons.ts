import type { CallOptions, IconRequest, IconAsset } from "@sol/core";
import { call } from "../core/bridge.js";

export interface IconsAPI {
  resolve(request: IconRequest, options?: CallOptions): Promise<IconAsset>;
}

export const icons: IconsAPI = {
  resolve: (request, options) => call("icons.resolve", { request }, options),
};
