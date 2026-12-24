import { describe, expect, it } from "vite-plus/test";
import { extractOutline, findActiveSymbolIndex } from "../outline.js";

describe("code and document outline extraction", () => {
  it("extracts JSON object keys with line numbers", () => {
    const json = '{\n  "deviceUid": "qxkj-test2",\n  "nested": {\n    "title": "demo"\n  }\n}';
    const symbols = extractOutline(json, "json");
    expect(symbols.map((s) => [s.name, s.line, s.depth])).toEqual([
      ["deviceUid", 2, 0],
      ["nested", 3, 0],
      ["title", 4, 1],
    ]);
    expect(findActiveSymbolIndex(symbols, 3)).toBe(1);
  });

  it("extracts TypeScript, Rust, and Markdown symbols", () => {
    const ts = "export interface User {}\nexport function loadUser() {}\nconst run = () => {};";
    expect(extractOutline(ts, "typescript").map((s) => s.name)).toEqual([
      "User",
      "loadUser",
      "run",
    ]);

    const rs = "pub struct AppState {}\nimpl AppState {\n    pub fn init() {}\n}";
    expect(extractOutline(rs, "rust").map((s) => s.name)).toEqual(["AppState", "AppState", "init"]);

    const md = "# Title\n```ts\n# not heading\n```\n## Section";
    expect(extractOutline(md, "markdown").map((s) => [s.name, s.depth])).toEqual([
      ["Title", 0],
      ["Section", 1],
    ]);
  });
});
