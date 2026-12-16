import type {
  JsonObject,
  JsonValue,
  Language,
  LocalizedText,
  SettingsField,
  SettingsForm,
  SettingsLanguages,
} from "@sol/core";

const SPAN: Record<number, string> = {
  1: "col-span-12 @min-[360px]:col-span-1",
  2: "col-span-12 @min-[360px]:col-span-2",
  3: "col-span-12 @min-[360px]:col-span-3",
  4: "col-span-12 @min-[360px]:col-span-4",
  5: "col-span-12 @min-[360px]:col-span-5",
  6: "col-span-12 @min-[360px]:col-span-6",
  7: "col-span-12 @min-[360px]:col-span-7",
  8: "col-span-12 @min-[360px]:col-span-8",
  9: "col-span-12 @min-[360px]:col-span-9",
  10: "col-span-12 @min-[360px]:col-span-10",
  11: "col-span-12 @min-[360px]:col-span-11",
  12: "col-span-12",
};

export function spanClass(span: number | undefined): string {
  return (span !== undefined && SPAN[span]) || "col-span-12";
}

export function resolveLocalizedText(
  value: LocalizedText | undefined,
  language: Language,
): string | undefined {
  if (value === undefined) return undefined;
  if (typeof value === "string") return value;
  const entries = new Map(
    Object.entries(value).map(([locale, text]) => [locale.toLowerCase(), text] as const),
  );
  const exact = entries.get(language.toLowerCase());
  if (exact?.trim()) return exact;
  const base = language.split("-")[0]!.toLowerCase();
  const matched = entries.get(base);
  if (matched?.trim()) return matched;
  for (const fallback of ["zh-cn", "en-us"]) {
    const text = entries.get(fallback);
    if (text?.trim()) return text;
  }
  return Object.values(value).find((text) => text.trim());
}

export type Translate = (key: string) => string;

function languageEntry(
  languages: SettingsLanguages | undefined,
  key: string,
  language: Language,
): string | undefined {
  if (!languages) return undefined;
  const entries = new Map(
    Object.entries(languages).map(([locale, text]) => [locale.toLowerCase(), text] as const),
  );
  const candidates = [language.toLowerCase()];
  const base = language.split("-")[0]!.toLowerCase();
  if (!candidates.includes(base)) candidates.push(base);
  for (const fallback of ["zh-cn", "en-us"]) {
    if (!candidates.includes(fallback)) candidates.push(fallback);
  }
  for (const locale of candidates) {
    const text = entries.get(locale)?.[key];
    if (text?.trim()) return text;
  }
  for (const texts of Object.values(languages)) {
    const text = texts[key];
    if (text?.trim()) return text;
  }
  return undefined;
}

export function resolveSettingsText(
  value: LocalizedText | undefined,
  language: Language,
  languages: SettingsLanguages | undefined,
  translate: Translate = (key) => key,
): string | undefined {
  const resolved = resolveLocalizedText(value, language);
  if (resolved === undefined || !resolved.startsWith("t:")) return resolved;
  const key = resolved.slice(2).trim();
  if (!key) return resolved;
  return languageEntry(languages, key, language) ?? (translate(key) || key);
}

export function fieldLabel(
  field: SettingsField,
  language: Language = "zh-CN",
  languages?: SettingsLanguages,
  translate?: Translate,
): string {
  return resolveSettingsText(field.label, language, languages, translate)?.trim() || field.key;
}

export function hasVisibleFields(form: SettingsForm | null | undefined): boolean {
  return (form?.fields ?? []).some(
    (field) =>
      !field.hidden ||
      (field.type === "object" && hasVisibleFields({ fields: field.fields ?? [] })),
  );
}

function isPlainObject(value: JsonValue | undefined): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function hasIncompleteRequiredFields(
  form: SettingsForm | null | undefined,
  values: JsonObject,
): boolean {
  for (const field of form?.fields ?? []) {
    if (field.hidden) continue;
    if (field.type === "input" && field.required) {
      const current = values[field.key];
      if (typeof current !== "string" || !current.trim()) return true;
    } else if (field.type === "object") {
      const raw = values[field.key];
      const nested = isPlainObject(raw) ? raw : {};
      if (hasIncompleteRequiredFields({ fields: field.fields ?? [] }, nested)) return true;
    } else if (field.type === "list") {
      const raw = values[field.key];
      const items = Array.isArray(raw) ? raw : [];
      const itemForm: SettingsForm = { fields: field.item?.fields ?? [] };
      for (const item of items) {
        if (isPlainObject(item) && hasIncompleteRequiredFields(itemForm, item)) return true;
      }
    }
  }
  return false;
}

export function secretFields(fields: SettingsField[], prefix: string): string[] {
  const result: string[] = [];
  for (const field of fields) {
    const path = prefix ? `${prefix}.${field.key}` : field.key;
    if (field.type === "password") {
      result.push(path);
    } else if (field.type === "object") {
      result.push(...secretFields(field.fields ?? [], path));
    }
  }
  return result;
}

export function newListItem(fields: SettingsField[]): JsonObject {
  const value: JsonObject = { id: crypto.randomUUID() };
  Object.assign(value, defaultObject(fields));
  return value;
}

function defaultObject(fields: SettingsField[]): JsonObject {
  const value: JsonObject = {};
  for (const field of fields) {
    if (field.type === "password") continue;
    value[field.key] = defaultFieldValue(field);
  }
  return value;
}

function defaultFieldValue(field: SettingsField): JsonValue {
  if (field.type === "list") return [];
  if (field.type === "object") return defaultObject(field.fields ?? []);
  if (field.type === "select") return field.options?.[0]?.value ?? "";
  if (field.type === "boolean") return field.value === true;
  if (field.type === "number" || field.type === "integer") {
    return typeof field.value === "number" ? field.value : 0;
  }
  return typeof field.value === "string" ? field.value : "";
}
