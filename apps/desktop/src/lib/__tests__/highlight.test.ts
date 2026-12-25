import { expect, it } from "vite-plus/test";
import { highlightParts } from "../highlight.js";

it("maps normalized accented and full-width text back to the original graphemes", () => {
  expect(highlightParts("Cafe\u0301 ＣＨＲＯＭＥ", "cafe")).toEqual([
    { text: "Cafe\u0301", match: true },
    { text: " ＣＨＲＯＭＥ", match: false },
  ]);
  expect(highlightParts("ﬁle.txt", "fi")).toEqual([
    { text: "ﬁ", match: true },
    { text: "le.txt", match: false },
  ]);
});

it("highlights separated compact and fuzzy characters without altering the source", () => {
  const compact = highlightParts("Visual-Studio Code", "visualstudiocode", "compact");
  expect(
    compact
      .filter((part) => part.match)
      .map((part) => part.text)
      .join(""),
  ).toBe("VisualStudioCode");
  expect(compact.map((part) => part.text).join("")).toBe("Visual-Studio Code");
  expect(
    highlightParts("Chrome", "crm", "fuzzy")
      .filter((part) => part.match)
      .map((part) => part.text)
      .join(""),
  ).toBe("Crm");
  expect(highlightParts("Visual Studio Code", "vsc", "fuzzy")).toEqual([
    { text: "V", match: true },
    { text: "isual ", match: false },
    { text: "S", match: true },
    { text: "tudio ", match: false },
    { text: "C", match: true },
    { text: "ode", match: false },
  ]);
  expect(highlightParts("Chrome", "chrome", "target")).toEqual([{ text: "Chrome", match: false }]);
});
