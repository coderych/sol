import type {
  CallOptions,
  ProcessRef,
  ProcessEntry,
  ProcessExecResult,
  ProcessQuery,
  TerminateResult,
} from "@sol/core";
import { call } from "../core/bridge.js";

/** `sol.process.exec` 的入参：命令、可选项目内工作目录与超时。 */
export interface ProcessExecInput {
  /** 项目授权签发的目录令牌。 */
  token: string;
  /** 在项目目录内执行的 shell 命令（Windows cmd / 其它平台 sh）。 */
  command: string;
  /** 相对项目根目录的目录；省略时在根目录执行。 */
  cwd?: string;
  /** 超时毫秒数，宿主会夹到 1–600 秒。 */
  timeoutMs?: number;
  /**
   * 危险命令（递归删除、强制推送、格式化、下载后执行等）的二次确认标记。
   * 未带该标记时宿主返回 `CONFIRM_REQUIRED`，调用方应先让用户确认再重试。
   */
  confirmed?: boolean;
}

export interface ProcessAPI {
  list(query?: ProcessQuery, options?: CallOptions): Promise<ProcessEntry[]>;
  /** 在已授权的项目目录内执行一条 shell 命令并收集输出。 */
  exec(input: ProcessExecInput, options?: CallOptions): Promise<ProcessExecResult>;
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
  exec: (input, options) => {
    const execTimeout =
      input.timeoutMs !== undefined && Number.isFinite(input.timeoutMs)
        ? input.timeoutMs
        : undefined;
    const bridgeTimeout =
      options?.timeoutMs !== undefined && Number.isFinite(options.timeoutMs)
        ? options.timeoutMs
        : Math.max((execTimeout ?? 120_000) + 2_000, 30_000);
    return call(
      "process.exec",
      {
        token: input.token,
        command: input.command,
        ...(input.cwd ? { cwd: input.cwd } : {}),
        ...(input.timeoutMs !== undefined ? { timeoutMs: input.timeoutMs } : {}),
        ...(input.confirmed !== undefined ? { confirmed: input.confirmed } : {}),
      },
      { ...options, timeoutMs: bridgeTimeout },
    );
  },
};
