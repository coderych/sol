/** 归一化只用于匹配，执行层始终保留调用方原始文本。 */
export function normalizeQuery(raw: string): string {
  return raw.normalize("NFKC").replace(/\s+/g, " ").trim().toLocaleLowerCase();
}
