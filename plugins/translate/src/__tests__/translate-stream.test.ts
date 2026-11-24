import { describe, expect, it } from "vite-plus/test";
import type { HttpResponse } from "@sol/sdk";
import {
  STREAM_IDLE_TIMEOUT_MS,
  STREAM_TIMEOUT_MS,
  buildRequest,
  failureMessage,
  parseFullStream,
  parseStreamEvent,
  parseStreamFallback,
  systemPrompt,
  type ProviderConfig,
} from "../lib/translate.js";

const openaiProvider: ProviderConfig = {
  id: "a",
  name: "OpenAI",
  format: "openai",
  baseUrl: "https://api.openai.com/v1",
  model: "gpt-4o-mini",
};
const anthropicProvider: ProviderConfig = {
  id: "a",
  name: "Claude",
  format: "anthropic",
  baseUrl: "https://api.anthropic.com",
  model: "claude-sonnet-4-5",
};

function response(status: number, body: HttpResponse["body"]): HttpResponse {
  return { status, headers: {}, body };
}

describe("stream request building", () => {
  it("builds OpenAI stream requests with stream:true and Accept SSE", () => {
    const request = buildRequest(openaiProvider, " hello ", "zh-CN", "translate", { stream: true });
    expect(request).toMatchObject({
      method: "POST",
      url: "https://api.openai.com/v1/chat/completions",
      stream: true,
      headers: {
        "Content-Type": "application/json",
        Accept: "text/event-stream",
      },
      body: {
        model: "gpt-4o-mini",
        messages: [
          { role: "system", content: systemPrompt("zh-CN") },
          { role: "user", content: "hello" },
        ],
        temperature: 0,
        stream: true,
      },
      responseType: "text",
      maxResponseBytes: 1024 * 1024,
      idleTimeoutMs: STREAM_IDLE_TIMEOUT_MS,
      timeoutMs: STREAM_TIMEOUT_MS,
    });
    expect(STREAM_IDLE_TIMEOUT_MS).toBe(30_000);
    expect(STREAM_TIMEOUT_MS).toBe(120_000);
  });

  it("builds Anthropic stream requests with stream:true", () => {
    const request = buildRequest(anthropicProvider, "hello", "ja", "translate", { stream: true });
    expect(request).toMatchObject({
      method: "POST",
      url: "https://api.anthropic.com/v1/messages",
      stream: true,
      headers: {
        "Content-Type": "application/json",
        "anthropic-version": "2023-06-01",
        Accept: "text/event-stream",
      },
      body: {
        model: "claude-sonnet-4-5",
        max_tokens: 8192,
        temperature: 0,
        system: systemPrompt("ja"),
        messages: [{ role: "user", content: "hello" }],
        stream: true,
      },
      responseType: "text",
      maxResponseBytes: 1024 * 1024,
      idleTimeoutMs: STREAM_IDLE_TIMEOUT_MS,
      timeoutMs: STREAM_TIMEOUT_MS,
    });
  });

  it("keeps non-stream requests unchanged", () => {
    const openai = buildRequest(openaiProvider, "hello", "zh-CN");
    expect(openai.stream).toBeUndefined();
    expect(openai.responseType).toBe("json");
    expect(openai).not.toHaveProperty("idleTimeoutMs");
    expect(openai).not.toHaveProperty("timeoutMs");
    expect(openai.headers).toEqual({ "Content-Type": "application/json" });
    expect(openai.body).toMatchObject({ stream: false });
    const anthropic = buildRequest(anthropicProvider, "hello", "zh-CN", undefined, {
      stream: false,
    });
    expect(anthropic.stream).toBeUndefined();
    expect(anthropic.responseType).toBe("json");
    expect(anthropic.headers).toEqual({
      "Content-Type": "application/json",
      "anthropic-version": "2023-06-01",
    });
    expect(anthropic.body).not.toHaveProperty("stream");
  });
});

describe("stream event parsing", () => {
  it("parses OpenAI delta content and DONE", () => {
    expect(
      parseStreamEvent(openaiProvider, JSON.stringify({ choices: [{ delta: { content: "你" } }] })),
    ).toEqual({ delta: "你" });
    expect(
      parseStreamEvent(
        openaiProvider,
        JSON.stringify({
          choices: [
            {
              delta: {
                content: [
                  { type: "text", text: "你" },
                  { type: "text", text: "好" },
                ],
              },
            },
          ],
        }),
      ),
    ).toEqual({ delta: "你好" });
    expect(parseStreamEvent(openaiProvider, "[DONE]")).toEqual({ done: true });
    expect(
      parseStreamEvent(
        openaiProvider,
        JSON.stringify({ choices: [{ delta: { role: "assistant", content: null } }] }),
      ),
    ).toEqual({});
    expect(
      parseStreamEvent(
        openaiProvider,
        JSON.stringify({ choices: [{ delta: {}, finish_reason: "stop" }] }),
      ),
    ).toEqual({});
    expect(parseStreamEvent(openaiProvider, "")).toEqual({});
    expect(parseStreamEvent(openaiProvider, "not-json")).toEqual({});
  });

  it("parses Anthropic content_block_delta and message_stop", () => {
    expect(
      parseStreamEvent(
        anthropicProvider,
        JSON.stringify({
          type: "content_block_delta",
          index: 0,
          delta: { type: "text_delta", text: "你" },
        }),
      ),
    ).toEqual({ delta: "你" });
    expect(
      parseStreamEvent(
        anthropicProvider,
        JSON.stringify({
          type: "content_block_delta",
          index: 0,
          delta: { type: "input_json_delta", partial_json: "{}" },
        }),
      ),
    ).toEqual({});
    expect(
      parseStreamEvent(
        anthropicProvider,
        JSON.stringify({ type: "message_delta", delta: { stop_reason: "end_turn" } }),
      ),
    ).toEqual({});
    expect(parseStreamEvent(anthropicProvider, JSON.stringify({ type: "message_stop" }))).toEqual({
      done: true,
    });
    expect(
      parseStreamEvent(anthropicProvider, JSON.stringify({ type: "message_start", message: {} })),
    ).toEqual({});
  });

  it("throws on provider error events", () => {
    expect(() =>
      parseStreamEvent(
        anthropicProvider,
        JSON.stringify({
          type: "error",
          error: { type: "overloaded_error", message: "Overloaded" },
        }),
      ),
    ).toThrow(/Claude.*Overloaded/);
    expect(() =>
      parseStreamEvent(
        openaiProvider,
        JSON.stringify({ error: { message: "rate limited", type: "rate_limit" } }),
      ),
    ).toThrow(/OpenAI.*rate limited/);
  });

  it("reconstructs the full text from the final SSE body", () => {
    const openaiBody = [
      'data: {"choices":[{"delta":{"content":"你"}}]}',
      "",
      'data: {"choices":[{"delta":{"content":"好"}}]}',
      "",
      "data: [DONE]",
      "",
      'data: {"choices":[{"delta":{"content":"忽略"}}]}',
      "",
      'data: {"choices":[{"delta":{"content":"也忽略"}}]}',
    ].join("\n");
    expect(parseFullStream(openaiProvider, openaiBody)).toBe("你好");

    const anthropicBody = [
      ": keepalive",
      'data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"你"}}',
      "",
      "event: content_block_delta",
      'data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"好"}}',
      "",
      'data: {"type":"content_block_delta",',
      'data: "delta":{"type":"text_delta","text":"!"}}',
      "",
      'data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}',
      "",
      'data: {"type":"message_stop"}',
      "",
    ].join("\r\n");
    expect(parseFullStream(anthropicProvider, anthropicBody)).toBe("你好!");
  });

  it("strips a leading BOM and trims the final text like non-stream parsing", () => {
    const body = [
      '\uFEFFdata: {"choices":[{"delta":{"content":"  你"}}]}',
      "",
      'data: {"choices":[{"delta":{"content":"好  "}}]}',
      "",
      "data: [DONE]",
      "",
    ].join("\n");
    expect(parseFullStream(openaiProvider, body)).toBe("你好");
  });

  it("returns an empty string for non-SSE or object bodies", () => {
    expect(parseFullStream(openaiProvider, '{"choices":[]}')).toBe("");
    expect(parseFullStream(openaiProvider, { choices: [] })).toBe("");
  });
});

describe("stream fallback", () => {
  it("falls back to JSON when the stream produced no deltas", () => {
    expect(
      parseStreamFallback(
        openaiProvider,
        response(200, { choices: [{ message: { content: " 完整译文 " } }] }),
      ),
    ).toBe("完整译文");
    expect(
      parseStreamFallback(
        anthropicProvider,
        response(200, '{"content":[{"type":"text","text":"你好"}]}'),
      ),
    ).toBe("你好");
  });

  it("throws when the body is neither SSE deltas nor JSON", () => {
    expect(() =>
      parseStreamFallback(
        openaiProvider,
        response(200, 'data: {"choices":[{"delta":{"content":"你"}}]}\n\n'),
      ),
    ).toThrow("未返回流式内容");
  });

  it("surfaces provider errors from fallback JSON", () => {
    expect(() =>
      parseStreamFallback(openaiProvider, response(401, { error: { message: "invalid api key" } })),
    ).toThrow(/401.*invalid api key/);
  });

  it("returns a failure message for non-2xx responses even when the body contains SSE deltas", () => {
    // UI 在最终对账前用 failureMessage 拒绝非 2xx，避免把错误响应当成译文。
    expect(
      failureMessage(
        openaiProvider,
        response(503, 'data: {"choices":[{"delta":{"content":"你"}}]}'),
      ),
    ).toMatch(/OpenAI.*503/);
    expect(failureMessage(anthropicProvider, response(429, 'data: {"type":"error"}'))).toMatch(
      /Claude.*429/,
    );
  });
});
