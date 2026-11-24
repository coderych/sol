import { describe, expect, it } from "vite-plus/test";
import { commandIcon } from "../command-icons.js";
import { hostCommandDescriptors } from "../host-commands.js";

describe("command icons", () => {
  it("每个宿主指令都有专属图标", () => {
    const fallback = commandIcon("unknown:command");
    for (const command of hostCommandDescriptors((key) => key)) {
      expect(commandIcon(command.id).component, command.id).not.toBe(fallback.component);
    }
  });
});
