import { describe, expect, it } from "vite-plus/test";
import { matchCommands } from "../commands";
import type { CommandDescriptor, InputCapsule } from "../../contracts";

const paths: InputCapsule = {
  revision: 1,
  items: [
    {
      kind: "files",
      id: "paths",
      paths: ["C:/ONE.PNG", "C:/folder"],
      tokens: ["file", "folder"],
      kinds: ["file", "folder"],
    },
  ],
};
describe("插件候选匹配", () => {
  it("纯图片胶囊能产生图片候选，尺寸与 MIME 必须同时满足", () => {
    const commands: CommandDescriptor[] = [
      {
        id: "image",
        name: "图像",
        matches: [{ type: "image", mimeTypes: ["image/png"], minWidth: 100, maxHeight: 300 }],
      },
      { id: "text", name: "文本", matches: [{ type: "text" }] },
    ];
    const image: InputCapsule = {
      revision: 1,
      items: [
        {
          kind: "image",
          id: "image",
          path: "controlled",
          width: 200,
          height: 200,
          mimeType: "image/png",
        },
      ],
    };
    expect(matchCommands(commands, "", image).map(({ command }) => command.id)).toEqual(["image"]);
    expect(
      matchCommands(commands, "", {
        ...image,
        items: [
          {
            ...image.items[0]!,
            kind: "image",
            id: "image",
            path: "controlled",
            width: 99,
            height: 200,
            mimeType: "image/png",
          },
        ],
      }),
    ).toEqual([]);
  });
  it("混合路径逐项检查类型、总数量和可用事实", () => {
    const commands: CommandDescriptor[] = [
      {
        id: "mixed",
        name: "混合",
        matches: [{ type: "paths", itemTypes: ["file", "folder"], minCount: 2, maxCount: 2 }],
      },
      { id: "files", name: "文件", matches: [{ type: "paths", itemTypes: ["file"] }] },
    ];
    expect(matchCommands(commands, "", paths).map(({ command }) => command.id)).toEqual(["mixed"]);
    const unknown: InputCapsule = {
      revision: 1,
      items: [{ kind: "files", id: "u", paths: ["unknown"], tokens: ["u"] }],
    };
    expect(matchCommands(commands, "", unknown)).toEqual([]);
  });
  it("文件扩展名忽略大小写，同一指令 OR 命中去重", () => {
    const command: CommandDescriptor = {
      id: "png",
      name: "PNG",
      matches: [
        { type: "keyword", value: "png" },
        { type: "file", extensions: ["png"], minCount: 1 },
        { type: "paths" },
      ],
    };
    expect(matchCommands([command], "png", paths)).toHaveLength(1);
    expect(matchCommands([command], "png", paths)[0]!.score).toBe(1000);
    expect(
      matchCommands([{ ...command, matches: [{ type: "file", extensions: ["jpg"] }] }], "", paths),
    ).toEqual([]);
  });
  it.each(["127.0.0.1", "2001:db8::1", "::1"])("IP 规则匹配真实地址 %s", (query) => {
    expect(
      matchCommands(
        [{ id: "ip", name: "IP", matches: [{ type: "text", format: "ip" }] }],
        query,
        null,
      ),
    ).toHaveLength(1);
  });
  it.each(["256.1.1.1", "hello::world", "1.2.3", "01.2.3.4"])("IP 规则拒绝无效地址 %s", (query) => {
    expect(
      matchCommands(
        [{ id: "ip", name: "IP", matches: [{ type: "text", format: "ip" }] }],
        query,
        null,
      ),
    ).toEqual([]);
  });
});
