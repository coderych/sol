import type { JsonObject } from "@sol/core";
import { call } from "../core/bridge.js";

export interface LogAPI {
  debug(message: string, fields?: JsonObject): void;
  info(message: string, fields?: JsonObject): void;
  warn(message: string, fields?: JsonObject): void;
  error(message: string, fields?: JsonObject): void;
}

export const log: LogAPI = {
  debug: (message, fields) => {
    void call("log.write", { level: "debug", message, fields }).catch(() => {});
  },
  info: (message, fields) => {
    void call("log.write", { level: "info", message, fields }).catch(() => {});
  },
  warn: (message, fields) => {
    void call("log.write", { level: "warn", message, fields }).catch(() => {});
  },
  error: (message, fields) => {
    void call("log.write", { level: "error", message, fields }).catch(() => {});
  },
};
