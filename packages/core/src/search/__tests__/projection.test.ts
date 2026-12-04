import { describe, expect, it } from "vite-plus/test";
import { recentResults } from "../projection.js";
import type { CommandDescriptor, UsageRecord } from "../../contracts/index.js";

describe("recent results", () => {
  it("carries the plugin command icon URL into launcher results", () => {
    const commands: CommandDescriptor[] = [
      {
        id: "com.sol.ip:copy",
        name: "复制本机 IP",
        iconUrl: "data:image/png;base64,AAAA",
        development: true,
      },
    ];
    const usage: UsageRecord[] = [
      {
        key: "command:com.sol.ip:copy",
        kind: "command",
        target: "com.sol.ip:copy",
        title: "复制本机 IP",
        useCount: 2,
        lastUsedAt: 10,
      },
    ];
    const [result] = recentResults(usage, 10, [], commands);
    expect(result?.commandId).toBe("com.sol.ip:copy");
    expect(result?.iconUrl).toBe("data:image/png;base64,AAAA");
    expect(result?.development).toBe(true);
  });
});
