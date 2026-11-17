import type {
  CallOptions,
  ProcessRef,
  ProcessEntry,
  ProcessQuery,
  TerminateResult,
} from "@sol/core";
import { call } from "../core/bridge.js";

export interface ProcessAPI {
  list(query?: ProcessQuery, options?: CallOptions): Promise<ProcessEntry[]>;
  terminate(
    process: ProcessRef,
    mode?: "graceful" | "force",
    options?: CallOptions,
  ): Promise<TerminateResult>;
}

export const process: ProcessAPI = {
  list: (query, options) => call("process.list", { query: query ?? {} }, options),
  terminate: (process, mode, options) =>
    call("process.terminate", { process, mode: mode ?? "graceful" }, options),
};
