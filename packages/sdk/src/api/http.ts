import type { CallOptions, HttpRequest, HttpResponse } from "@sol/core";
import { call } from "../core/bridge.js";

export interface HttpAPI {
  request(request: HttpRequest, options?: CallOptions): Promise<HttpResponse>;
}

export const http: HttpAPI = {
  request: (request, options) => call("http.request", { request }, options),
};
