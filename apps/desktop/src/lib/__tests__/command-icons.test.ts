import { existsSync } from "node:fs";
import { expect, it } from "vite-plus/test";
import { commandIcon } from "../command-icons.js";
import { HOST_COMMAND_IDS } from "@sol/core";

it("Sol 指令使用本地图标，系统设置由宿主提供", () => {
  expect(commandIcon("sol:about")).toBe("/app-icon.png");
  const icons = HOST_COMMAND_IDS.filter((id) => !id.startsWith("sol:system:")).map(commandIcon);
  expect(new Set(icons).size).toBe(icons.length);
  expect(commandIcon("sol:system:proxy")).toBeNull();
  for (const icon of icons) {
    const base = icon === "/app-icon.png" ? "../../../public" : "../../..";
    const file = new URL(`${base}${icon}`, import.meta.url);
    expect(existsSync(file), file.pathname).toBe(true);
  }
  expect(commandIcon("unknown:command")).toBeNull();
});
