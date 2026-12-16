import { SolError } from "@sol/sdk";
import type { HttpAuth, HttpRequest, HttpResponse, JsonObject, JsonValue } from "@sol/sdk";

export type ProviderFormat = "openai" | "anthropic";
export type TargetLanguage = "zh-CN" | "zh-TW" | "en" | "ja" | "ko" | "fr" | "de" | "es" | "ru";
export type TranslationMode = "translate" | "explain";

export const DEFAULT_PROVIDER = "";
export const DEFAULT_TARGET: TargetLanguage = "zh-CN";
export const DEFAULT_MODE: TranslationMode = "translate";
export const TRANSLATION_MODES: readonly TranslationMode[] = ["translate", "explain"];
export const MODE_LABELS: Record<TranslationMode, string> = {
  translate: "翻译",
  explain: "解释",
};
export const PROVIDER_FORMATS: readonly ProviderFormat[] = ["openai", "anthropic"];
export const TARGET_LANGUAGES: readonly TargetLanguage[] = [
  "zh-CN",
  "zh-TW",
  "en",
  "ja",
  "ko",
  "fr",
  "de",
  "es",
  "ru",
];
export const FORMAT_LABELS: Record<ProviderFormat, string> = {
  openai: "OpenAI 兼容",
  anthropic: "Anthropic",
};
export const TARGET_LABELS: Record<TargetLanguage, string> = {
  "zh-CN": "简体中文",
  "zh-TW": "繁體中文",
  en: "英语",
  ja: "日语",
  ko: "韩语",
  fr: "法语",
  de: "德语",
  es: "西班牙语",
  ru: "俄语",
};
export const TARGET_PROMPT_NAMES: Record<TargetLanguage, string> = {
  "zh-CN": "Simplified Chinese",
  "zh-TW": "Traditional Chinese",
  en: "English",
  ja: "Japanese",
  ko: "Korean",
  fr: "French",
  de: "German",
  es: "Spanish",
  ru: "Russian",
};

export const MAX_TEXT_LENGTH = 50_000;

const MAX_RESPONSE_BYTES = 1024 * 1024;
const ANTHROPIC_MAX_TOKENS = 8192;
// 宿主 fuzzy 匹配会额外生成中文关键词的拼音别名（翻译 → fanyi/fy），需一并剔除。
const TRIGGERS = ["翻译", "fanyi", "fy", "translate"] as const;

export const STREAM_IDLE_TIMEOUT_MS = 30_000;
export const STREAM_TIMEOUT_MS = 120_000;

export interface ProviderConfig {
  id: string;
  name: string;
  format: ProviderFormat;
  baseUrl: string;
  model: string;
}

export type SecretPresence = Record<string, boolean>;

export interface Preferences {
  target: TargetLanguage;
  activeProvider: string;
  providers: ProviderConfig[];
}

export interface ProviderOption {
  config: ProviderConfig;
  usable: boolean;
  reason: string;
}

export interface RequestBuildOptions {
  stream?: boolean;
}

export interface StreamDelta {
  delta?: string;
  done?: boolean;
}

export function isProviderFormat(value: unknown): value is ProviderFormat {
  return typeof value === "string" && (PROVIDER_FORMATS as readonly string[]).includes(value);
}

export function isTargetLanguage(value: unknown): value is TargetLanguage {
  return typeof value === "string" && (TARGET_LANGUAGES as readonly string[]).includes(value);
}

export function isTranslationMode(value: unknown): value is TranslationMode {
  return typeof value === "string" && (TRANSLATION_MODES as readonly string[]).includes(value);
}

export function emptyInputMessage(mode: TranslationMode): string {
  return mode === "explain" ? "请粘贴要解释的报错或日志" : "请输入要翻译的内容";
}

export function secretFieldFor(id: string): string {
  return `providers.${id}.apiKey`;
}

export function hasProviderContent(provider: ProviderConfig): boolean {
  return Boolean(provider.name.trim() || provider.baseUrl.trim() || provider.model.trim());
}

export function normalizeBaseUrl(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return null;
  if (url.username || url.password || url.search || url.hash) return null;
  return trimmed.replace(/\/+$/, "");
}

export function providerConfigured(provider: ProviderConfig): boolean {
  return Boolean(
    provider.name.trim() && provider.model.trim() && normalizeBaseUrl(provider.baseUrl) !== null,
  );
}

export function readPreferences(values: JsonObject): Preferences {
  const seen = new Set<string>();
  const providers: ProviderConfig[] = [];
  const raw = values["providers"];
  for (const item of Array.isArray(raw) ? raw : []) {
    const provider = readProvider(item);
    if (!provider || seen.has(provider.id)) continue;
    seen.add(provider.id);
    providers.push(provider);
  }
  const active = values["activeProvider"];
  return {
    target: isTargetLanguage(values["target"]) ? values["target"] : DEFAULT_TARGET,
    activeProvider:
      typeof active === "string" && seen.has(active)
        ? active
        : (providers[0]?.id ?? DEFAULT_PROVIDER),
    providers,
  };
}

export function providerCards(preferences: Preferences): ProviderConfig[] {
  return preferences.providers.filter(hasProviderContent);
}

export function providerOptions(
  preferences: Preferences,
  secrets: SecretPresence,
): ProviderOption[] {
  return providerCards(preferences)
    .filter(providerConfigured)
    .map((config) => {
      const usable = Boolean(secrets[config.id]);
      return { config, usable, reason: usable ? "" : "未配置 API Key" };
    });
}

export function initialProvider(preferences: Preferences, secrets: SecretPresence): string | null {
  const configured = providerCards(preferences).filter(providerConfigured);
  const active = configured.find(
    (provider) => provider.id === preferences.activeProvider && secrets[provider.id],
  );
  if (active) return active.id;
  const usable = configured.find((provider) => secrets[provider.id]);
  if (usable) return usable.id;
  return configured[0]?.id ?? null;
}

export function missingKeyMessage(name: string): string {
  return `请在插件设置中为「${name}」配置 API Key`;
}

export function endpointFor(provider: ProviderConfig): string {
  const base = normalizeBaseUrl(provider.baseUrl);
  if (!base) throw new Error(`「${displayName(provider)}」的 BaseURL 无效`);
  const url = new URL(base);
  let path = url.pathname.replace(/\/+$/, "");
  if (provider.format === "openai") {
    if (!path.endsWith("/chat/completions")) path += "/chat/completions";
  } else if (!path.endsWith("/messages")) {
    path += path.endsWith("/v1") ? "/messages" : "/v1/messages";
  }
  url.pathname = path;
  return url.toString();
}

export function systemPrompt(target: TargetLanguage, mode: TranslationMode = DEFAULT_MODE): string {
  const language = TARGET_PROMPT_NAMES[target];
  if (mode === "explain") {
    return `You are a senior software engineer. The user will paste an error message, log, or stack trace. Explain what it means, identify the most likely cause, and propose concrete steps to fix it. Reply in ${language}. Be concise, structured, and practical.`;
  }
  return `You are a translation engine. Translate the user's text into ${language}. Reply with the translation only, without explanations or extra formatting. Preserve the original formatting.`;
}

export function buildRequest(
  provider: ProviderConfig,
  text: string,
  target: TargetLanguage,
  mode: TranslationMode,
  options: { stream: true },
): HttpRequest & { stream: true };
export function buildRequest(
  provider: ProviderConfig,
  text: string,
  target: TargetLanguage,
  mode?: TranslationMode,
  options?: RequestBuildOptions,
): HttpRequest;
export function buildRequest(
  provider: ProviderConfig,
  text: string,
  target: TargetLanguage,
  mode: TranslationMode = DEFAULT_MODE,
  options: RequestBuildOptions = {},
): HttpRequest {
  const content = text.trim();
  if (!content) throw new Error(emptyInputMessage(mode));
  if (content.length > MAX_TEXT_LENGTH) {
    throw new Error(`文本过长，请控制在 ${MAX_TEXT_LENGTH} 字符以内`);
  }
  if (!providerConfigured(provider)) {
    throw new Error(`「${displayName(provider)}」配置不完整，请检查名称、BaseURL 与模型`);
  }
  const url = endpointFor(provider);
  const prompt = systemPrompt(target, mode);
  const model = provider.model.trim();
  const stream = options.stream === true;
  const shared = {
    url,
    method: "POST" as const,
    auth: [authFor(provider)],
    responseType: stream ? ("text" as const) : ("json" as const),
    maxResponseBytes: MAX_RESPONSE_BYTES,
    ...(stream
      ? {
          stream: true as const,
          idleTimeoutMs: STREAM_IDLE_TIMEOUT_MS,
          timeoutMs: STREAM_TIMEOUT_MS,
        }
      : {}),
  };
  if (provider.format === "openai") {
    return {
      ...shared,
      headers: {
        "Content-Type": "application/json",
        ...(stream ? { Accept: "text/event-stream" } : {}),
      },
      body: {
        model,
        messages: [
          { role: "system", content: prompt },
          { role: "user", content },
        ],
        temperature: 0,
        stream,
      },
    };
  }
  return {
    ...shared,
    headers: {
      "Content-Type": "application/json",
      "anthropic-version": "2023-06-01",
      ...(stream ? { Accept: "text/event-stream" } : {}),
    },
    body: {
      model,
      max_tokens: ANTHROPIC_MAX_TOKENS,
      temperature: 0,
      system: prompt,
      messages: [{ role: "user", content }],
      ...(stream ? { stream: true } : {}),
    },
  };
}

export function parseResponse(provider: ProviderConfig, response: HttpResponse): string {
  if (response.status < 200 || response.status >= 300) {
    throw new Error(failureMessage(provider, response));
  }
  const body = jsonBody(response.body);
  const text = provider.format === "openai" ? openAIText(body) : anthropicText(body);
  if (!text) throw new Error(`${displayName(provider)} 翻译失败：响应中没有译文`);
  return text;
}

/**
 * 解析单条 SSE 事件的 data 内容。空 keepalive/无法识别的增量返回空对象；
 * 供应商错误对象抛出可读错误。
 */
export function parseStreamEvent(provider: ProviderConfig, data: string): StreamDelta {
  const trimmed = data.trim();
  if (!trimmed) return {};
  if (trimmed === "[DONE]") return { done: true };
  let payload: JsonValue;
  try {
    payload = JSON.parse(trimmed) as JsonValue;
  } catch {
    return {};
  }
  if (!isJsonObject(payload)) return {};
  const error = payload["error"];
  if (isJsonObject(error) || (typeof error === "string" && error.trim())) {
    throw new Error(streamError(provider, error));
  }
  return provider.format === "openai" ? openAIStreamDelta(payload) : anthropicStreamDelta(payload);
}

/**
 * 从最终 `HttpResponse.body` 的原始 SSE 文本重建完整译文。
 * 只读取 `data:` 字段，忽略注释与其他字段；`[DONE]`/`message_stop` 后停止。
 * 与非流式 `openAIText`/`anthropicText` 一致，去除首尾空白。
 */
export function parseFullStream(provider: ProviderConfig, body: HttpResponse["body"]): string {
  if (typeof body !== "string" || !body) return "";
  let text = "";
  for (const data of sseDataEvents(body)) {
    const event = parseStreamEvent(provider, data);
    if (event.delta) text += event.delta;
    if (event.done) break;
  }
  return text.trim();
}

/**
 * 服务端忽略 `stream` 时（2xx 且 body 是普通 JSON）按非流式响应解析；
 * body 既不是 SSE 增量（由 `parseFullStream` 处理）也不是 JSON 时抛错。
 */
export function parseStreamFallback(provider: ProviderConfig, response: HttpResponse): string {
  const body = response.body;
  if (typeof body === "string") {
    const trimmed = body.trim();
    const looksJson = trimmed.startsWith("{") || trimmed.startsWith("[");
    if (!looksJson && response.status >= 200 && response.status < 300) {
      throw new Error(`${displayName(provider)} 未返回流式内容`);
    }
  }
  return parseResponse(provider, response);
}

function* sseDataEvents(body: string): Generator<string> {
  // 宿主可能把 BOM 也累计进最终文本；只剥离一次流首 BOM，data 值内部的保留。
  const normalized = body.startsWith("\uFEFF") ? body.slice(1) : body;
  const lines = normalized.replace(/\r\n?/g, "\n").split("\n");
  let data: string[] = [];
  for (const line of lines) {
    if (line === "") {
      if (data.length > 0) {
        yield data.join("\n");
        data = [];
      }
      continue;
    }
    if (line.startsWith(":")) continue;
    const colon = line.indexOf(":");
    const field = colon === -1 ? line : line.slice(0, colon);
    if (field !== "data") continue;
    const value = colon === -1 ? "" : line.slice(colon + 1);
    data.push(value.startsWith(" ") ? value.slice(1) : value);
  }
  if (data.length > 0) yield data.join("\n");
}

function streamError(provider: ProviderConfig, error: JsonValue): string {
  const message = isJsonObject(error)
    ? firstString(error["message"], error["error_description"], error["code"], error["type"])
    : typeof error === "string"
      ? error.trim()
      : null;
  return `${displayName(provider)} 翻译失败：${message || "供应商返回了错误事件"}`;
}

function openAIStreamDelta(payload: JsonObject): StreamDelta {
  const choices = payload["choices"];
  const first = Array.isArray(choices) ? choices[0] : undefined;
  if (!isJsonObject(first)) return {};
  const delta = first["delta"];
  if (!isJsonObject(delta)) return {};
  const text = contentText(delta["content"]);
  return text ? { delta: text } : {};
}

function anthropicStreamDelta(payload: JsonObject): StreamDelta {
  const type = payload["type"];
  if (type === "content_block_delta") {
    const delta = payload["delta"];
    if (
      isJsonObject(delta) &&
      delta["type"] === "text_delta" &&
      typeof delta["text"] === "string" &&
      delta["text"]
    ) {
      return { delta: delta["text"] };
    }
    return {};
  }
  // 只有 message_stop 终止；message_delta 携带 stop_reason/usage，不是终止事件。
  if (type === "message_stop") return { done: true };
  return {};
}

function contentText(content: JsonValue | undefined): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  let joined = "";
  for (const part of content) {
    if (typeof part === "string") joined += part;
    else if (isJsonObject(part) && typeof part["text"] === "string") joined += part["text"];
  }
  return joined;
}

export function stripTrigger(query: string): string {
  const trimmed = query.trim();
  const lower = trimmed.toLowerCase();
  for (const trigger of TRIGGERS) {
    if (!lower.startsWith(trigger)) continue;
    const rest = trimmed.slice(trigger.length);
    if (rest === "" || /^[\s:：]/.test(rest)) {
      return rest.replace(/^[\s:：]+/, "").trim();
    }
  }
  return trimmed;
}

export function readableError(cause: unknown): string {
  if (cause instanceof SolError) {
    if (cause.code === "PERMISSION_DENIED") {
      return "该供应商的 BaseURL 尚未授权，请点击「授权网络访问」后重试";
    }
    if (cause.code === "NOT_FOUND") {
      return "该供应商的 API Key 尚未配置，请先在插件设置中保存";
    }
    if (cause.code === "TIMEOUT") return "请求超时，请稍后重试";
    if (cause.code === "NETWORK_ERROR") return "网络连接失败，请检查 BaseURL 与网络";
    if (cause.code === "QUOTA_EXCEEDED") return "文本或响应过大，请缩短后重试";
  }
  if (cause instanceof Error && cause.message) return cause.message;
  return "翻译失败，请稍后重试";
}

function readProvider(raw: JsonValue | undefined): ProviderConfig | null {
  if (!isJsonObject(raw)) return null;
  const id = text(raw["id"]);
  if (!id) return null;
  const rawFormat = raw["format"];
  if (rawFormat !== undefined && !isProviderFormat(rawFormat)) return null;
  return {
    id,
    name: text(raw["name"]),
    format: rawFormat ?? "openai",
    baseUrl: text(raw["baseUrl"]),
    model: text(raw["model"]),
  };
}

function text(value: JsonValue | undefined): string {
  return typeof value === "string" ? value.trim() : "";
}

function displayName(provider: ProviderConfig): string {
  return provider.name.trim() || "供应商";
}

function authFor(provider: ProviderConfig): HttpAuth {
  if (provider.format === "openai") {
    return {
      secretField: secretFieldFor(provider.id),
      placement: "header",
      name: "Authorization",
      prefix: "Bearer ",
    };
  }
  return {
    secretField: secretFieldFor(provider.id),
    placement: "header",
    name: "x-api-key",
  };
}

/** 非 2xx 的可读错误；流式 UI 在对账前用它拒绝错误响应（即使 body 含 SSE 文本）。 */
export function failureMessage(provider: ProviderConfig, response: HttpResponse): string {
  const detail = providerDetail(response.body);
  if (detail) {
    return `${displayName(provider)} 翻译失败（HTTP ${response.status}）：${detail}`;
  }
  return `${displayName(provider)} 翻译失败（HTTP ${response.status}），${statusHint(response.status)}`;
}

function statusHint(status: number): string {
  if (status === 401 || status === 403) return "请检查 API Key";
  if (status === 404) return "请检查 BaseURL 与模型";
  if (status === 429) return "请求过于频繁或额度不足，请稍后再试";
  if (status >= 500) return "服务暂时不可用，请稍后再试";
  return "请稍后再试";
}

function providerDetail(body: JsonValue): string | null {
  let value = body;
  if (typeof value === "string") {
    const text = value.trim();
    if (!text) return null;
    if (text.startsWith("{") || text.startsWith("[")) {
      try {
        value = JSON.parse(text) as JsonValue;
      } catch {
        return text.startsWith("<") ? null : text.slice(0, 160);
      }
    } else {
      return text.startsWith("<") ? null : text.slice(0, 160);
    }
  }
  if (!isJsonObject(value)) return null;
  const error = value["error"];
  if (isJsonObject(error)) {
    const message = firstString(error["message"], error["error_description"], error["code"]);
    if (message) return message;
  }
  return firstString(value["message"], value["error_description"], value["error_msg"]);
}

function firstString(...values: (JsonValue | undefined)[]): string | null {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

function jsonBody(body: JsonValue): JsonValue {
  if (typeof body !== "string") return body;
  try {
    return JSON.parse(body) as JsonValue;
  } catch {
    throw new Error("翻译服务返回了无法识别的响应");
  }
}

function openAIText(body: JsonValue): string {
  const choices = isJsonObject(body) ? body["choices"] : undefined;
  const first = Array.isArray(choices) ? choices[0] : undefined;
  const message = isJsonObject(first) ? first["message"] : undefined;
  const content = isJsonObject(message) ? message["content"] : undefined;
  return contentText(content).trim();
}

function anthropicText(body: JsonValue): string {
  const content = isJsonObject(body) ? body["content"] : undefined;
  if (!Array.isArray(content)) return "";
  let joined = "";
  for (const block of content) {
    if (isJsonObject(block) && block["type"] === "text" && typeof block["text"] === "string") {
      joined += block["text"];
    }
  }
  return joined.trim();
}

function isJsonObject(value: JsonValue | undefined): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
