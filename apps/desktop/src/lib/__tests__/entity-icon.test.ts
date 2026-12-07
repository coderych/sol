// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { createApp, h, nextTick, ref, type App } from "vue";
import EntityIcon from "../../components/EntityIcon.vue";
import { setThemeMode } from "../../composables/use-theme.js";

const mocks = vi.hoisted(() => ({
  settingsIcon: vi.fn().mockResolvedValue("/windows-settings.png"),
}));
vi.mock("@/lib/host", () => ({
  assetUrl: (path: string | null) => path,
  host: { systemSettingsIcon: mocks.settingsIcon },
}));

vi.mock("@/lib/icon-colors", () => ({
  imageIconColors: (image: HTMLImageElement) =>
    image.getAttribute("src") === "/square.png"
      ? {
          background: "rgb(2, 227, 111)",
          bounds: { left: 0.1, top: 0.1, width: 0.8, height: 0.8 },
        }
      : image.getAttribute("src") === "/blue.png"
        ? { background: "rgb(20, 100, 240)" }
        : { background: "rgb(21, 183, 76)" },
}));

let app: App;
let root: HTMLDivElement;
afterEach(() => {
  app.unmount();
  root.remove();
  setThemeMode("light");
});

it("自带方形底色的图标裁去透明留白并铺满圆角区域", async () => {
  mountIcon(ref("/square.png"));
  const image = root.querySelector("img")!;
  image.dispatchEvent(new Event("load"));
  await nextTick();
  expect(root.querySelector(".sol-entity-icon--square")).not.toBeNull();
  expect(image.style.width).toBe("125%");
  expect(image.style.height).toBe("125%");
  expect(image.style.left).toBe("-12.5%");
  expect(image.style.top).toBe("-12.5%");
});

it("开发预览图标显示 DEV 徽标", () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({ render: () => h(EntityIcon, { kind: "asset", src: "/blue.png", dev: true }) });
  app.mount(root);
  expect(root.querySelector(".sol-entity-icon__dev")?.textContent).toBe("DEV");
});

function mountIcon(source = ref("/blue.png")): void {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({ render: () => h(EntityIcon, { kind: "asset", src: source.value }) });
  app.mount(root);
}

function background(): string {
  return root
    .querySelector<HTMLElement>(".sol-entity-icon")!
    .style.getPropertyValue("--icon-background");
}

it("切换主题时相同图片不重新加载，仍保留已提取的底色", async () => {
  mountIcon();
  const image = root.querySelector("img")!;
  image.dispatchEvent(new Event("load"));
  await nextTick();
  expect(background()).toBe("rgb(20, 100, 240)");

  setThemeMode("dark");
  await nextTick();
  expect(root.querySelector("img")).toBe(image);
  expect(background()).toBe("rgb(20, 100, 240)");
});

it("更换图片时清除旧底色，并在新图片加载后适配新颜色", async () => {
  const source = ref("/blue.png");
  mountIcon(source);
  root.querySelector("img")!.dispatchEvent(new Event("load"));
  await nextTick();
  expect(background()).toBe("rgb(20, 100, 240)");

  source.value = "/green.png";
  await nextTick();
  expect(background()).toBe("");
  root.querySelector("img")!.dispatchEvent(new Event("load"));
  await nextTick();
  expect(background()).toBe("rgb(21, 183, 76)");
});

it("插件指令优先使用结果携带的 iconUrl", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({
    render: () =>
      h(EntityIcon, {
        kind: "command",
        commandId: "com.sol.ip:copy",
        src: "http://sol-plugin.localhost/com.sol.ip/public/icon.png",
      }),
  });
  app.mount(root);
  await nextTick();
  expect(root.querySelector("img")?.getAttribute("src")).toBe(
    "http://sol-plugin.localhost/com.sol.ip/public/icon.png",
  );
  expect(root.querySelector("img")?.hasAttribute("crossorigin")).toBe(false);
  expect(root.querySelector(".sol-entity-icon--plugin")).not.toBeNull();
});

it("插件窗口 iconUrl 使用 data URL 时铺满圆角区域", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({
    render: () =>
      h(EntityIcon, {
        kind: "asset",
        src: "data:image/png;base64,AAAA",
      }),
  });
  app.mount(root);
  await nextTick();
  expect(root.querySelector(".sol-entity-icon--plugin")).not.toBeNull();
  expect(root.querySelector(".sol-entity-icon--tile")).toBeNull();
});

it("内置指令使用与插件一致的彩色圆角底板", async () => {
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({
    render: () => h(EntityIcon, { kind: "command", commandId: "sol:settings" }),
  });
  app.mount(root);
  await nextTick();
  const wrapper = root.querySelector<HTMLElement>(".sol-entity-icon")!;
  expect(wrapper.style.getPropertyValue("--icon-background")).toBe("#4f46e5");
  expect(wrapper.querySelector("svg")).not.toBeNull();
});

it("系统设置显示 Windows 原生图标，复用组件切换命令时更新图标", async () => {
  const commandId = ref("sol:settings");
  root = document.createElement("div");
  document.body.append(root);
  app = createApp({ render: () => h(EntityIcon, { kind: "command", commandId: commandId.value }) });
  app.mount(root);
  expect(root.querySelector("svg")).not.toBeNull();

  commandId.value = "sol:system:proxy";
  await vi.waitFor(() => {
    expect(root.querySelector("img")?.getAttribute("src")).toBe("/windows-settings.png");
    expect(root.querySelector("svg")).toBeNull();
  });
  expect(mocks.settingsIcon).toHaveBeenCalledWith(96, false);

  setThemeMode("dark");
  await vi.waitFor(() => expect(mocks.settingsIcon).toHaveBeenCalledWith(96, true));
  commandId.value = "sol:settings";
  await nextTick();
  expect(root.querySelector("img")).toBeNull();
  expect(root.querySelector("svg")).not.toBeNull();
});
