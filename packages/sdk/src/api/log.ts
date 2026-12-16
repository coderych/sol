import type { JsonObject } from "@sol/core";
import { call } from "../core/bridge.js";

export interface LogAPI {
  debug(message: string, fields?: JsonObject): void;
  info(message: string, fields?: JsonObject): void;
  warn(message: string, fields?: JsonObject): void;
  error(message: string, fields?: JsonObject): void;
}

type LogLevel = "debug" | "info" | "warn" | "error";

function write(level: LogLevel, message: string, fields?: JsonObject): void {
  void call("log.write", { level, message, fields }).catch(() => {});
}

export const log: LogAPI = {
  debug: (message, fields) => write("debug", message, fields),
  info: (message, fields) => write("info", message, fields),
  warn: (message, fields) => write("warn", message, fields),
  error: (message, fields) => write("error", message, fields),
};
