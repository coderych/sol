/** 归一化只用于匹配，执行层始终保留调用方原始文本。 */
export function normalizeQuery(raw: string): string {
  return raw
    .normalize("NFKC")
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .normalize("NFC")
    .replace(/\s+/g, " ")
    .trim()
    .toLowerCase();
}

export function compactQuery(text: string): string {
  return text.replace(/[\s\-_.·/\\]+/g, "");
}

/** 数字、版本与 IP 只进行明确匹配，不采用模糊与数字快选。 */
export function isLiteralQuery(raw: string): boolean {
  const query = normalizeQuery(raw);
  return (
    /^-?\d+(?:\.\d+)*$/.test(query) || /^(?:[\da-f]{0,4}:){2,}[\da-f:.]*(?:%[\w.-]+)?$/i.test(query)
  );
}
