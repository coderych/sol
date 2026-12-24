import { describe, expect, it } from "vite-plus/test";
import {
  AUTO_LANGUAGE_ID,
  detectLanguageFromContent,
  detectLanguageId,
  languageLabel,
  loadLanguageExtension,
  resolveEffectiveLanguage,
  tryFormatJson,
  tryMinifyJson,
} from "../languages.js";

describe("languages detection and JSON formatting", () => {
  it("detects languages from filenames and extensions", () => {
    expect(detectLanguageId("App.vue")).toBe("vue");
    expect(detectLanguageId("bridge.rs")).toBe("rust");
    expect(detectLanguageId("index.tsx")).toBe("tsx");
    expect(detectLanguageId("Dockerfile")).toBe("dockerfile");
    expect(detectLanguageId("Cargo.lock")).toBe("toml");
    expect(detectLanguageId("README.md")).toBe("markdown");
    expect(detectLanguageId("notes.txt")).toBe("plain");
    expect(languageLabel("typescript")).toBe("TypeScript");
  });

  it("auto-detects language from code and note content, including large or partial JSON", () => {
    expect(detectLanguageFromContent('{"name":"sol","ok":true}')).toBe("json");
    const bigJson = JSON.stringify(
      {
        deviceUid: "qxkj-test2",
        payload: "x".repeat(12_000),
      },
      null,
      2,
    );
    expect(detectLanguageFromContent(bigJson)).toBe("json");
    expect(
      detectLanguageFromContent('  "deviceUid": "qxkj-test2",\n  "deviceName": "胸牌01",'),
    ).toBe("json");
    expect(detectLanguageFromContent("SELECT id, name FROM users WHERE active = 1;")).toBe("sql");
    expect(
      detectLanguageFromContent('pub fn main() -> Result<(), Error> { println!("hi"); }'),
    ).toBe("rust");
    expect(
      detectLanguageFromContent(
        "import { ref } from 'vue';\nexport interface User { id: string; }",
      ),
    ).toBe("typescript");
    expect(detectLanguageFromContent("# 需求规格说明书\n\n- [x] 完成草稿")).toBe("markdown");
    expect(detectLanguageFromContent("今天下午三点开会，记得带测试账号")).toBe("plain");
    expect(resolveEffectiveLanguage(AUTO_LANGUAGE_ID, '{"a": 1}')).toBe("json");
  });

  it("loads CodeMirror language extensions asynchronously", async () => {
    expect(await loadLanguageExtension("json")).not.toBeNull();
    expect(await loadLanguageExtension("typescript")).not.toBeNull();
    expect(await loadLanguageExtension("plain")).toBeNull();
  });

  it("formats and minifies JSON safely", () => {
    const formatted = tryFormatJson('{"b":1,"a":[2,3]}', 2);
    expect(formatted.ok).toBe(true);
    if (formatted.ok) {
      expect(formatted.value).toBe('{\n  "b": 1,\n  "a": [\n    2,\n    3\n  ]\n}\n');
    }
    const minified = tryMinifyJson('{\n  "ok": true\n}');
    expect(minified).toEqual({ ok: true, value: '{"ok":true}' });
    expect(tryFormatJson("{invalid").ok).toBe(false);
  });
});
