/**
 * 富文本就地编辑的序列化：把 contenteditable 里的 DOM 还原成 Markdown。
 * 只覆盖 markdown-it 渲染出来的标签结构，未知标签按纯文本处理，避免把外部 HTML 带进笔记。
 */

const BLOCK_TAGS = new Set([
  "P",
  "DIV",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "UL",
  "OL",
  "BLOCKQUOTE",
  "PRE",
  "HR",
  "TABLE",
  "FIGURE",
  "SECTION",
  "ARTICLE",
]);

function escapeText(value: string): string {
  return value
    .replace(/\u00a0/g, " ")
    .replace(/\\/g, "\\\\")
    .replace(/`/g, "\\`");
}

function inline(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) return escapeText(node.textContent ?? "");
  if (!(node instanceof HTMLElement)) return "";
  switch (node.tagName) {
    case "STRONG":
    case "B": {
      const text = inlineChildren(node);
      return text ? `**${text}**` : "";
    }
    case "EM":
    case "I": {
      const text = inlineChildren(node);
      return text ? `*${text}*` : "";
    }
    case "DEL":
    case "S":
    case "STRIKE": {
      const text = inlineChildren(node);
      return text ? `~~${text}~~` : "";
    }
    case "CODE": {
      const text = node.textContent ?? "";
      return text ? `\`${text}\`` : "";
    }
    case "A": {
      const text = inlineChildren(node) || node.textContent || "";
      const href = node.getAttribute("href") ?? "";
      return href ? `[${text}](${href})` : text;
    }
    case "IMG": {
      return `![${node.getAttribute("alt") ?? ""}](${node.getAttribute("src") ?? ""})`;
    }
    case "BR":
      // renderer 关闭了 breaks，单个换行需要两个空格才是硬换行。
      return "  \n";
    case "SPAN": {
      const source = node.getAttribute("data-src");
      if (source) {
        return `![${node.getAttribute("data-alt") ?? ""}](${source})`;
      }
      if (node.classList.contains("sol-task-box")) return "";
      return inlineChildren(node);
    }
    case "INPUT":
      return "";
    default:
      return inlineChildren(node);
  }
}

function inlineChildren(node: Node): string {
  let result = "";
  node.childNodes.forEach((child) => {
    result += inline(child);
  });
  return result;
}

function serializeList(list: HTMLElement, indent: string): string {
  const ordered = list.tagName === "OL";
  const lines: string[] = [];
  let index = 1;
  for (const item of Array.from(list.children)) {
    if (item.tagName !== "LI") continue;
    const nested = Array.from(item.children).filter(
      (child) => child.tagName === "UL" || child.tagName === "OL",
    );
    const clone = item.cloneNode(true) as HTMLElement;
    for (const child of Array.from(clone.children)) {
      if (child.tagName === "UL" || child.tagName === "OL") child.remove();
    }
    const box = clone.querySelector(".sol-task-box");
    const checked = box?.classList.contains("is-checked") ?? false;
    box?.remove();
    const text = inline(clone)
      .replace(/\u00a0/g, " ")
      .replace(/\s+/g, " ")
      .trim();
    const marker = box ? `- [${checked ? "x" : " "}] ` : ordered ? `${index}. ` : "- ";
    const line = `${indent}${marker}${text}`;
    // 空的待办项必须保留 `- [ ] ` 的行尾空格，否则再次解析会退化成普通文字。
    lines.push(box ? line : line.trimEnd());
    for (const child of nested) {
      lines.push(serializeList(child as HTMLElement, `${indent}  `));
    }
    index += 1;
  }
  return lines.join("\n");
}

function serializeElement(element: HTMLElement): string {
  switch (element.tagName) {
    case "H1":
    case "H2":
    case "H3":
    case "H4":
    case "H5":
    case "H6": {
      const level = Number(element.tagName.slice(1));
      const text = inlineChildren(element).trim();
      return text ? `${"#".repeat(level)} ${text}` : "";
    }
    case "UL":
    case "OL":
      return serializeList(element, "");
    case "BLOCKQUOTE": {
      const content = serializeNodes(element).trim();
      if (!content) return "";
      return content
        .split("\n")
        .map((line) => (line ? `> ${line}` : ">"))
        .join("\n");
    }
    case "PRE": {
      const code = element.querySelector("code");
      const text = (code ? code.textContent : element.textContent) ?? "";
      const language =
        (element as HTMLElement).dataset.lang ??
        /language-([\w-]+)/.exec(code?.className ?? "")?.[1] ??
        "";
      const fence = text.includes("```") ? "````" : "```";
      return `${fence}${language}\n${text.replace(/\n$/, "")}\n${fence}`;
    }
    case "HR":
      return "---";
    case "TABLE":
      return serializeTable(element as HTMLTableElement);
    case "P":
    case "DIV":
    default: {
      const text = inlineChildren(element).trim();
      return text;
    }
  }
}

function serializeNodes(root: Node): string {
  const hasBlock = Array.from(root.childNodes).some(
    (child) => child instanceof HTMLElement && BLOCK_TAGS.has(child.tagName),
  );
  if (!hasBlock) return inlineChildren(root);
  const parts: string[] = [];
  root.childNodes.forEach((child) => {
    if (child.nodeType === Node.TEXT_NODE) {
      const text = (child.textContent ?? "").trim();
      if (text) parts.push(text);
      return;
    }
    if (!(child instanceof HTMLElement)) return;
    if (child.classList.contains("sol-table-wrap")) {
      const table = child.querySelector("table");
      if (table) parts.push(serializeTable(table));
      return;
    }
    const part = serializeElement(child);
    if (part) parts.push(part);
  });
  return parts.join("\n\n");
}

/** 把正在编辑的富文本块序列化为 Markdown 源码。 */
export function serializeRichBlock(root: HTMLElement): string {
  return serializeNodes(root)
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** 富文本块是否应当使用富文本编辑器；代码、表格、HTML 与分割线仍编辑源码。 */
export function isRichKind(kind: string): boolean {
  return kind !== "code" && kind !== "table" && kind !== "html" && kind !== "hr";
}

type TableAlign = "left" | "center" | "right" | "";

function cellAlign(cell: HTMLElement | undefined): TableAlign {
  if (!cell) return "";
  const value = cell.style.textAlign || cell.getAttribute("align") || "";
  return value === "left" || value === "center" || value === "right" ? value : "";
}

function cellText(cell: HTMLElement): string {
  return inlineChildren(cell)
    .replace(/\u00a0/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .replace(/\|/g, "\\|");
}

function alignMarker(align: TableAlign): string {
  if (align === "left") return ":---";
  if (align === "center") return ":---:";
  if (align === "right") return "---:";
  return "---";
}

/** 把可编辑的表格还原成 GFM 表格源码，保留表头、对齐与单元格内的行内格式。 */
export function serializeTable(table: HTMLTableElement): string {
  const headRow = table.querySelector("thead tr");
  const bodyRows = Array.from(table.querySelectorAll("tbody tr"));
  const headerCells = headRow
    ? Array.from(headRow.children).filter(
        (cell): cell is HTMLElement => cell instanceof HTMLElement,
      )
    : [];
  const firstBody = bodyRows[0];
  const bodyCells = firstBody
    ? Array.from(firstBody.children).filter(
        (cell): cell is HTMLElement => cell instanceof HTMLElement,
      )
    : [];
  const columns = Math.max(headerCells.length, bodyCells.length, 1);
  const header = headerCells.map(cellText);
  while (header.length < columns) header.push("");
  const separator = Array.from({ length: columns }, (_, index) =>
    alignMarker(cellAlign(headerCells[index] ?? bodyCells[index])),
  );
  const lines = [`| ${header.join(" | ")} |`, `| ${separator.join(" | ")} |`];
  for (const row of bodyRows) {
    const cells = Array.from(row.children)
      .filter((cell): cell is HTMLElement => cell instanceof HTMLElement)
      .map(cellText);
    while (cells.length < columns) cells.push("");
    lines.push(`| ${cells.slice(0, columns).join(" | ")} |`);
  }
  return lines.join("\n");
}

/** 单个行内元素对应的 Markdown 源码，用于在光标进入时显示标记。 */
export function inlineSource(element: HTMLElement): string {
  return inline(element);
}
