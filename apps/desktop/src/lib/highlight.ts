export interface HighlightPart {
  text: string;
  match: boolean;
}

/** 只在首个命中位置高亮；查询为空时原样返回。 */
export function highlightParts(text: string, query: string): HighlightPart[] {
  const needle = query.toLocaleLowerCase();
  const lower = text.toLocaleLowerCase();
  const index = needle.length > 0 ? lower.indexOf(needle) : -1;
  if (index < 0) {
    return [{ text, match: false }];
  }
  return [
    { text: text.slice(0, index), match: false },
    { text: text.slice(index, index + needle.length), match: true },
    { text: text.slice(index + needle.length), match: false },
  ].filter((part) => part.text.length > 0);
}
