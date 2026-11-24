import { describe, expect, it } from "vite-plus/test";
import { dictionaries, translate } from "../../composables/use-i18n.js";

const locales = ["zh-CN", "en-US"] as const;

describe("host i18n dictionaries", () => {
  it("keeps zh/en dictionaries key-identical", () => {
    expect(Object.keys(dictionaries["zh-CN"]).sort()).toEqual(
      Object.keys(dictionaries["en-US"]).sort(),
    );
  });

  it("has no empty translations", () => {
    for (const locale of locales) {
      for (const [key, value] of Object.entries(dictionaries[locale])) {
        expect(value.trim(), `${locale} ${key}`).not.toBe("");
      }
    }
  });

  it("renders the incompatible SDK reason with localized parameters", () => {
    expect(
      translate("plugins.incompatibleReason", { required: "^0.1.0", current: "0.2.0" }, "en-US"),
    ).toBe("Requires Sol SDK ^0.1.0, current 0.2.0");
  });
});
