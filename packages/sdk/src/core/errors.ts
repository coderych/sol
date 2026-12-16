import type { SolErrorCode, JsonObject } from "@sol/core";

export class SolError extends Error {
  constructor(
    public readonly code: SolErrorCode,
    message: string,
    public readonly details?: JsonObject,
  ) {
    super(message);
    this.name = "SolError";
  }
}

export function asSolError(error: unknown): SolError {
  if (error instanceof SolError) return error;
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const payload = error as { code: SolErrorCode; message: string; details?: JsonObject };
    return new SolError(payload.code, payload.message, payload.details);
  }
  if (error instanceof Error && error.message) {
    return new SolError("IO_ERROR", error.message);
  }
  return new SolError("IO_ERROR", "宿主调用失败");
}
