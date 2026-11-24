import { describe, expect, it } from "vite-plus/test";
import type { SettingsField } from "@sol/core";
import {
  fieldLabel,
  hasVisibleFields,
  newListItem,
  resolveLocalizedText,
  resolveSettingsText,
  secretFields,
  spanClass,
} from "../plugin-settings-form.js";

const fields: SettingsField[] = [
  {
    key: "target",
    type: "select",
    label: "目标语言",
    value: "zh-CN",
    options: [{ label: "简体中文", value: "zh-CN" }],
  },
  { key: "count", type: "integer", min: 1, max: 10 },
  { key: "enabled", type: "boolean" },
  { key: "token", type: "password", label: "API Key" },
  { key: "note", type: "input", value: "hello" },
  { key: "group", type: "object", fields: [{ key: "nested", type: "password" }] },
  {
    key: "items",
    type: "list",
    item: {
      fields: [
        { key: "name", type: "input" },
        { key: "secret", type: "password" },
      ],
    },
  },
];

describe("plugin settings form", () => {
  it("finds visible fields", () => {
    expect(hasVisibleFields({ fields })).toBe(true);
    expect(hasVisibleFields({ fields: [{ key: "x", type: "input", hidden: true }] })).toBe(false);
    expect(hasVisibleFields({ fields: [] })).toBe(false);
    expect(
      hasVisibleFields({
        fields: [{ key: "group", type: "object", hidden: true, fields: [] }],
      }),
    ).toBe(false);
  });

  it("lists secret fields with path prefixes", () => {
    expect(secretFields(fields, "")).toEqual(["token", "group.nested"]);
    expect(secretFields(fields, "root")).toEqual(["root.token", "root.group.nested"]);
    expect(
      secretFields(
        [{ key: "items", type: "list", item: { fields: [{ key: "secret", type: "password" }] } }],
        "items.a1",
      ),
    ).toEqual([]);
  });

  it("builds new list items with stable ids and defaults", () => {
    const item = newListItem([
      { key: "name", type: "input", value: "N" },
      {
        key: "format",
        type: "select",
        options: [
          { label: "A", value: "a" },
          { label: "B", value: "b" },
        ],
      },
      { key: "count", type: "number" },
      { key: "enabled", type: "boolean", value: true },
      { key: "token", type: "password" },
      { key: "tags", type: "list", item: { fields: [{ key: "name", type: "input" }] } },
      { key: "group", type: "object", fields: [{ key: "url", type: "input", value: "u" }] },
      { key: "hiddenFlag", type: "input", hidden: true, value: "h" },
    ]);
    expect(typeof item.id).toBe("string");
    expect((item.id as string).length).toBeGreaterThan(0);
    expect(item.name).toBe("N");
    expect(item.format).toBe("a");
    expect(item.count).toBe(0);
    expect(item.enabled).toBe(true);
    expect("token" in item).toBe(false);
    expect(item.tags).toEqual([]);
    expect(item.group).toEqual({ url: "u" });
    expect(item.hiddenFlag).toBe("h");
  });

  it("maps spans and labels", () => {
    expect(spanClass(6)).toContain("col-span-6");
    expect(spanClass(undefined)).toBe("col-span-12");
    expect(fieldLabel({ key: "x", type: "input" })).toBe("x");
    expect(fieldLabel({ key: "x", type: "input", label: "名称" })).toBe("名称");
  });

  it("resolves localized text by locale with deterministic fallbacks", () => {
    expect(resolveLocalizedText("名称", "en-US")).toBe("名称");
    expect(resolveLocalizedText({ "zh-CN": "目标语言", "en-US": "Target" }, "en-US")).toBe(
      "Target",
    );
    expect(resolveLocalizedText({ en: "Target" }, "en-US")).toBe("Target");
    expect(resolveLocalizedText({ "zh-CN": "目标" }, "en-US")).toBe("目标");
    expect(resolveLocalizedText({ fr: "Cible" }, "en-US")).toBe("Cible");
    expect(resolveLocalizedText({ "en-US": "  ", en: "Fallback" }, "en-US")).toBe("Fallback");
    expect(resolveLocalizedText({ "en-US": " " }, "en-US")).toBeUndefined();
  });

  it("resolves t: keys from the plugin language table before the host dictionary", () => {
    const languages = {
      "zh-CN": { target: "目标语言", shared: "插件中文" },
      "en-US": { target: "Target language" },
      en: { shared: "Shared base" },
    };
    const host = (key: string) => (key === "plugins.settings" ? "Plugin settings" : key);

    expect(resolveSettingsText("t:target", "en-US", languages, host)).toBe("Target language");
    expect(resolveSettingsText("t:target", "zh-CN", languages, host)).toBe("目标语言");
    expect(resolveSettingsText("t:shared", "en-US", languages, host)).toBe("Shared base");
    expect(
      resolveSettingsText("t:target", "en-US", { "zh-CN": { target: "插件中文" } }, host),
    ).toBe("插件中文");
    expect(resolveSettingsText("t:plugins.settings", "en-US", languages, host)).toBe(
      "Plugin settings",
    );
    expect(resolveSettingsText("t:missing", "en-US", languages, host)).toBe("missing");
    expect(resolveSettingsText("plain", "en-US", languages, host)).toBe("plain");
    expect(resolveSettingsText("t:", "en-US", languages, host)).toBe("t:");
    expect(resolveSettingsText({ "en-US": "t:target" }, "en-US", languages, host)).toBe(
      "Target language",
    );
  });

  it("resolves t: keys from top-level languages", () => {
    const languages = {
      "zh-CN": { "limit.label": "每次加载条数" },
      "en-US": { "limit.label": "Items per page" },
    };
    expect(resolveSettingsText("t:limit.label", "en-US", languages)).toBe("Items per page");
    expect(resolveSettingsText("t:limit.label", "zh-CN", languages)).toBe("每次加载条数");
  });

  it("localizes field labels and falls back to the field key", () => {
    expect(
      fieldLabel(
        {
          key: "target",
          type: "input",
          label: { "zh-CN": "目标语言", "en-US": "Target language" },
        },
        "en-US",
      ),
    ).toBe("Target language");
    expect(fieldLabel({ key: "target", type: "input", label: {} }, "en-US")).toBe("target");
  });
});
