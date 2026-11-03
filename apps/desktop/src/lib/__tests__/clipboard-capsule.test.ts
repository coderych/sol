// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, type App } from "vue";
import type { CapsuleItem } from "@sol/core";
import ClipboardCapsule from "../../components/ClipboardCapsule.vue";

vi.mock("@/components/EntityIcon.vue", () => ({
  default: {
    props: ["kind", "path", "size"],
    template: '<i :data-kind="kind" :data-path="path" :data-size="size" />',
  },
}));
let app: App;
let root: HTMLDivElement;
afterEach(() => {
  app.unmount();
  root.remove();
});

it("路径中的图片仍使用文件图标，独立图片保持真实缩略图类型", () => {
  const items: CapsuleItem[] = [
    {
      kind: "files",
      id: "paths",
      paths: ["C:\\image.png", "C:\\notes.txt"],
      tokens: ["image-token", "notes-token"],
      kinds: ["file", "file"],
    },
    {
      kind: "image",
      id: "image",
      path: "C:\\cache\\pixels.png",
      thumbPath: "C:\\cache\\thumb.png",
      width: 100,
      height: 50,
    },
  ];
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ClipboardCapsule, { items });
  app.mount(root);
  const icons = [...root.querySelectorAll<HTMLElement>("i")];
  expect(icons.map((icon) => icon.dataset.kind)).toEqual(["file", "image"]);
  expect(icons.map((icon) => icon.dataset.size)).toEqual(["16", "28"]);
  expect(items[0]).toMatchObject({ kind: "files", paths: ["C:\\image.png", "C:\\notes.txt"] });
});

it("点击长文本胶囊仍把完整原文与正确索引交给输入框", () => {
  const text = "  完整文本\n" + "内容".repeat(30) + "  ";
  const activate = vi.fn();
  root = document.createElement("div");
  document.body.append(root);
  app = createApp(ClipboardCapsule, {
    items: [{ kind: "text", id: "text", text }],
    onActivate: activate,
  });
  app.mount(root);
  root.querySelector<HTMLButtonElement>("button")!.click();
  expect(activate).toHaveBeenCalledWith(0);
  expect(root.querySelector("[title]")?.getAttribute("title")).toBe(text);
});
