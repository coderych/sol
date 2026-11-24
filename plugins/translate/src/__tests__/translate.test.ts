import { describe, expect, it } from "vite-plus/test";
import { SolError } from "@sol/sdk";
import type { HttpResponse, JsonObject } from "@sol/sdk";
import {
  DEFAULT_MODE,
  DEFAULT_PROVIDER,
  DEFAULT_TARGET,
  FORMAT_LABELS,
  MAX_TEXT_LENGTH,
  MODE_LABELS,
  PROVIDER_FORMATS,
  TARGET_LANGUAGES,
  TARGET_PROMPT_NAMES,
  TRANSLATION_MODES,
  buildRequest,
  emptyInputMessage,
  endpointFor,
  hasProviderContent,
  initialProvider,
  isProviderFormat,
  isTargetLanguage,
  isTranslationMode,
  missingKeyMessage,
  normalizeBaseUrl,
  parseResponse,
  providerCards,
  providerConfigured,
  providerOptions,
  readableError,
  readPreferences,
  secretFieldFor,
  stripTrigger,
  systemPrompt,
  type ProviderConfig,
  type SecretPresence,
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

function provider(format: "openai" | "anthropic", baseUrl: string): ProviderConfig {
  return { id: "a", name: "Provider", format, baseUrl, model: "model" };
}

describe("constants", () => {
  it("declares formats, defaults and length limits", () => {
    expect(PROVIDER_FORMATS).toEqual(["openai", "anthropic"]);
    expect(DEFAULT_PROVIDER).toBe("");
    expect(DEFAULT_TARGET).toBe("zh-CN");
    expect(MAX_TEXT_LENGTH).toBe(50_000);
    expect(FORMAT_LABELS).toEqual({ openai: "OpenAI 兼容", anthropic: "Anthropic" });
  });

  it("keeps the target language catalog and English prompt names", () => {
    expect(TARGET_LANGUAGES).toEqual(["zh-CN", "zh-TW", "en", "ja", "ko", "fr", "de", "es", "ru"]);
    expect(TARGET_PROMPT_NAMES["zh-CN"]).toBe("Simplified Chinese");
    expect(TARGET_PROMPT_NAMES["zh-TW"]).toBe("Traditional Chinese");
    expect(Object.keys(TARGET_PROMPT_NAMES)).toEqual([...TARGET_LANGUAGES]);
  });
});

describe("guards and provider helpers", () => {
  it("recognizes formats and target languages", () => {
    expect(isProviderFormat("anthropic")).toBe(true);
    expect(isProviderFormat("deepl")).toBe(false);
    expect(isTargetLanguage("zh-TW")).toBe(true);
    expect(isTargetLanguage("fr-CA")).toBe(false);
  });

  it("maps provider ids to declared secret fields", () => {
    expect(secretFieldFor("abc-1")).toBe("providers.abc-1.apiKey");
  });

  it("detects provider content", () => {
    const empty = { id: "a", name: "", format: "openai" as const, baseUrl: "", model: "" };
    expect(hasProviderContent(empty)).toBe(false);
    expect(hasProviderContent({ ...empty, model: "m" })).toBe(true);
  });
});

describe("base urls", () => {
  it("normalizes valid http(s) base urls", () => {
    expect(normalizeBaseUrl("  https://api.openai.com/v1/  ")).toBe("https://api.openai.com/v1");
    expect(normalizeBaseUrl("http://localhost:11434/v1")).toBe("http://localhost:11434/v1");
    expect(normalizeBaseUrl("https://api.deepseek.com")).toBe("https://api.deepseek.com");
  });

  it("rejects invalid or ambiguous base urls", () => {
    expect(normalizeBaseUrl("")).toBeNull();
    expect(normalizeBaseUrl("not a url")).toBeNull();
    expect(normalizeBaseUrl("ftp://x.dev")).toBeNull();
    expect(normalizeBaseUrl("https://user:pass@x.dev")).toBeNull();
    expect(normalizeBaseUrl("https://x.dev/v1?q=1")).toBeNull();
    expect(normalizeBaseUrl("https://x.dev/v1#a")).toBeNull();
  });

  it("requires name, model and a valid base url to configure a provider", () => {
    expect(providerConfigured(openaiProvider)).toBe(true);
    expect(providerConfigured({ ...openaiProvider, name: " " })).toBe(false);
    expect(providerConfigured({ ...openaiProvider, model: "" })).toBe(false);
    expect(providerConfigured({ ...openaiProvider, baseUrl: "" })).toBe(false);
  });

  it("composes endpoints for both formats", () => {
    expect(endpointFor(provider("openai", "https://api.openai.com/v1"))).toBe(
      "https://api.openai.com/v1/chat/completions",
    );
    expect(endpointFor(provider("openai", "https://api.deepseek.com"))).toBe(
      "https://api.deepseek.com/chat/completions",
    );
    expect(endpointFor(provider("openai", "http://localhost:11434/v1/"))).toBe(
      "http://localhost:11434/v1/chat/completions",
    );
    expect(endpointFor(provider("openai", "https://x.dev/v1/chat/completions"))).toBe(
      "https://x.dev/v1/chat/completions",
    );
    expect(endpointFor(provider("anthropic", "https://api.anthropic.com"))).toBe(
      "https://api.anthropic.com/v1/messages",
    );
    expect(endpointFor(provider("anthropic", "https://api.anthropic.com/v1"))).toBe(
      "https://api.anthropic.com/v1/messages",
    );
    expect(endpointFor(provider("anthropic", "https://gw.dev/anthropic"))).toBe(
      "https://gw.dev/anthropic/v1/messages",
    );
    expect(endpointFor(provider("anthropic", "https://api.anthropic.com/v1/messages"))).toBe(
      "https://api.anthropic.com/v1/messages",
    );
  });

  it("rejects endpoint composition for an invalid base url", () => {
    expect(() => endpointFor(provider("openai", "bad"))).toThrow("BaseURL");
  });
});

describe("settings parsing", () => {
  const values: JsonObject = {
    target: "ja",
    activeProvider: "b",
    providers: [
      {
        id: "a",
        name: "DeepSeek",
        format: "openai",
        baseUrl: "https://api.deepseek.com",
        model: "deepseek-chat",
      },
      {
        id: "b",
        name: "Claude",
        format: "anthropic",
        baseUrl: "https://api.anthropic.com",
        model: "claude-sonnet-4-5",
      },
      { id: "c" },
    ],
  };

  it("reads provider lists by stable id", () => {
    const preferences = readPreferences(values);
    expect(preferences.target).toBe("ja");
    expect(preferences.activeProvider).toBe("b");
    expect(preferences.providers.map((item) => item.id)).toEqual(["a", "b", "c"]);
    expect(preferences.providers[0]?.name).toBe("DeepSeek");
    expect(preferences.providers[2]).toEqual({
      id: "c",
      name: "",
      format: "openai",
      baseUrl: "",
      model: "",
    });
    expect(providerCards(preferences).map((item) => item.id)).toEqual(["a", "b"]);
  });

  it("skips list entries without a unique stable id", () => {
    const preferences = readPreferences({
      providers: [{ name: "无 ID" }, { id: "a", name: "A" }, { id: "a", name: "重复" }],
    });
    expect(preferences.providers.map((item) => item.id)).toEqual(["a"]);
    expect(preferences.providers[0]?.name).toBe("A");
  });

  it("falls back to defaults when the active provider is unknown", () => {
    const preferences = readPreferences({ target: "xx", activeProvider: "zz" });
    expect(preferences.target).toBe("zh-CN");
    expect(preferences.activeProvider).toBe(DEFAULT_PROVIDER);
    expect(providerCards(preferences)).toEqual([]);
  });

  it("defaults the active provider to the first list item", () => {
    expect(readPreferences({ providers: [{ id: "x" }] }).activeProvider).toBe("x");
  });

  it("defaults an invalid format to openai", () => {
    expect(
      readPreferences({ providers: [{ id: "a", format: "invalid" }] }).providers[0]?.format,
    ).toBe("openai");
  });

  it("selects the initial provider by availability", () => {
    const preferences = readPreferences(values);
    expect(initialProvider(preferences, { a: false, b: true })).toBe("b");
    expect(initialProvider(preferences, { a: false, b: false })).toBe("a");
    expect(initialProvider(readPreferences({}), {})).toBeNull();
    const activeFirst = { ...preferences, activeProvider: "a" };
    expect(initialProvider(activeFirst, { a: true, b: true })).toBe("a");
  });

  it("lists configured providers with availability reasons", () => {
    const preferences = readPreferences(values);
    const options = providerOptions(preferences, { a: false, b: true });
    expect(options.map((option) => [option.config.id, option.usable, option.reason])).toEqual([
      ["a", false, "未配置 API Key"],
      ["b", true, ""],
    ]);
    expect(missingKeyMessage("Claude")).toContain("Claude");
    expect(missingKeyMessage("Claude")).toContain("API Key");
  });
});

describe("request building", () => {
  it("builds an OpenAI compatible request", () => {
    const request = buildRequest(openaiProvider, " hello ", "zh-CN");
    expect(request).toMatchObject({
      method: "POST",
      url: "https://api.openai.com/v1/chat/completions",
      auth: [
        {
          secretField: "providers.a.apiKey",
          placement: "header",
          name: "Authorization",
          prefix: "Bearer ",
        },
      ],
      headers: { "Content-Type": "application/json" },
      body: {
        model: "gpt-4o-mini",
        messages: [
          { role: "system", content: systemPrompt("zh-CN") },
          { role: "user", content: "hello" },
        ],
        temperature: 0,
        stream: false,
      },
      responseType: "json",
      maxResponseBytes: 1024 * 1024,
    });
    expect(request.stream).toBeUndefined();
    expect(request).not.toHaveProperty("idleTimeoutMs");
    expect(request).not.toHaveProperty("timeoutMs");
    expect(systemPrompt("zh-CN")).toContain("Simplified Chinese");
    expect(systemPrompt("zh-TW")).toContain("Traditional Chinese");
  });

  it("builds an Anthropic request", () => {
    const request = buildRequest(anthropicProvider, "hello", "ja");
    expect(request).toMatchObject({
      method: "POST",
      url: "https://api.anthropic.com/v1/messages",
      auth: [{ secretField: "providers.a.apiKey", placement: "header", name: "x-api-key" }],
      headers: {
        "Content-Type": "application/json",
        "anthropic-version": "2023-06-01",
      },
      body: {
        model: "claude-sonnet-4-5",
        max_tokens: 8192,
        temperature: 0,
        system: systemPrompt("ja"),
        messages: [{ role: "user", content: "hello" }],
      },
      responseType: "json",
      maxResponseBytes: 1024 * 1024,
    });
    expect(request.stream).toBeUndefined();
    expect(request.body).not.toHaveProperty("stream");
    expect(request).not.toHaveProperty("idleTimeoutMs");
    expect(request).not.toHaveProperty("timeoutMs");
  });

  it("rejects empty, oversized and misconfigured inputs", () => {
    expect(() => buildRequest(openaiProvider, "   ", "zh-CN")).toThrow("请输入要翻译的内容");
    expect(() => buildRequest(openaiProvider, "x".repeat(MAX_TEXT_LENGTH + 1), "zh-CN")).toThrow(
      "文本过长",
    );
    expect(() => buildRequest({ ...openaiProvider, baseUrl: "bad" }, "hi", "zh-CN")).toThrow(
      "配置不完整",
    );
  });

  it("builds an explanation request in the selected language", () => {
    const error = "TypeError: Cannot read properties of undefined (reading 'id')";
    const request = buildRequest(openaiProvider, error, "zh-CN", "explain");
    expect(request).toMatchObject({
      body: {
        messages: [
          { role: "system", content: systemPrompt("zh-CN", "explain") },
          { role: "user", content: error },
        ],
        temperature: 0,
      },
    });
    expect(systemPrompt("zh-CN", "explain")).toContain("Simplified Chinese");
    expect(systemPrompt("zh-CN", "explain")).toContain("fix");
    expect(systemPrompt("zh-CN", "explain")).not.toContain("translation engine");
    expect(() => buildRequest(openaiProvider, "  ", "zh-CN", "explain")).toThrow("解释");
  });

  it("validates translation modes", () => {
    expect(isTranslationMode("explain")).toBe(true);
    expect(isTranslationMode("translate")).toBe(true);
    expect(isTranslationMode("review")).toBe(false);
    expect(TRANSLATION_MODES).toEqual(["translate", "explain"]);
    expect(DEFAULT_MODE).toBe("translate");
    expect(MODE_LABELS).toEqual({ translate: "翻译", explain: "解释" });
    expect(emptyInputMessage("translate")).toContain("翻译");
    expect(emptyInputMessage("explain")).toContain("解释");
  });
});

describe("response parsing", () => {
  it("reads OpenAI content strings and content parts", () => {
    expect(
      parseResponse(
        openaiProvider,
        response(200, { choices: [{ message: { content: " 你好 " } }] }),
      ),
    ).toBe("你好");
    expect(
      parseResponse(
        openaiProvider,
        response(200, {
          choices: [
            {
              message: {
                content: [
                  { type: "text", text: "你" },
                  { type: "text", text: "好" },
                ],
              },
            },
          ],
        }),
      ),
    ).toBe("你好");
  });

  it("reads all Anthropic text blocks and parses JSON strings", () => {
    expect(
      parseResponse(
        anthropicProvider,
        response(200, {
          content: [
            { type: "text", text: "你" },
            { type: "thinking", text: "忽略" },
            { type: "text", text: "好" },
          ],
        }),
      ),
    ).toBe("你好");
    expect(
      parseResponse(anthropicProvider, response(200, '{"content":[{"type":"text","text":"hi"}]}')),
    ).toBe("hi");
  });

  it("rejects responses without a translation", () => {
    expect(() => parseResponse(openaiProvider, response(200, { choices: [] }))).toThrow("没有译文");
    expect(() => parseResponse(openaiProvider, response(200, "<html>bad</html>"))).toThrow(
      "无法识别",
    );
  });

  it("surfaces provider errors with hints", () => {
    expect(() =>
      parseResponse(openaiProvider, response(401, { error: { message: "invalid api key" } })),
    ).toThrow(/401.*invalid api key/);
    expect(() => parseResponse(openaiProvider, response(429, ""))).toThrow(/429.*频率|429.*额度/);
  });
});

describe("trigger stripping and host errors", () => {
  it("strips a leading trigger followed by a delimiter", () => {
    expect(stripTrigger("fy hello")).toBe("hello");
    expect(stripTrigger("FY: hello")).toBe("hello");
    expect(stripTrigger("翻译 你好")).toBe("你好");
    expect(stripTrigger("翻译：你好")).toBe("你好");
    expect(stripTrigger("translate: 你好")).toBe("你好");
    expect(stripTrigger("fanyi")).toBe("");
    expect(stripTrigger("FANYI: hello")).toBe("hello");
    expect(stripTrigger("fanyi 你好")).toBe("你好");
    expect(stripTrigger("fanyix hello")).toBe("fanyix hello");
    expect(stripTrigger("fyy hello")).toBe("fyy hello");
    expect(stripTrigger("翻译")).toBe("");
  });

  it("maps host errors to actionable messages", () => {
    expect(readableError(new SolError("PERMISSION_DENIED", "x"))).toContain("授权网络访问");
    expect(readableError(new SolError("NOT_FOUND", "x"))).toContain("API Key");
    expect(readableError(new SolError("TIMEOUT", "x"))).toContain("请求超时");
    expect(readableError(new SolError("NETWORK_ERROR", "x"))).toContain("网络连接失败");
    expect(readableError(new Error("boom"))).toBe("boom");
    expect(readableError("x")).toBe("翻译失败，请稍后重试");
  });
});

describe("secrets presence", () => {
  it("accepts a partial presence map", () => {
    const presence: SecretPresence = { p1: true };
    expect(presence.p1).toBe(true);
  });
});
