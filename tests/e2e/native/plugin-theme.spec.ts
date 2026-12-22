import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { DEFAULT_PLUGIN_PREFERENCES, type SolSettings } from "@sol/core";
import {
  expect,
  invoke,
  nativeSettings,
  powershell,
  test,
  type NativeSession,
} from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const allPages = (native: NativeSession) => native.browser.contexts()[0]!.pages();
async function save(page: Page, values: Partial<SolSettings>) {
  const before = await nativeSettings(page);
  return invoke(page, "settings_save", {
    request: { value: { ...before.value, ...values }, expectedRevision: before.revision },
  });
}
async function install(page: Page, native: NativeSession) {
  const path = join(native.root, "theme-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  const ui = manifest.commands[1];
  manifest.commands = [
    ui,
    { ...ui, code: "detached", presentation: "detached", detachable: undefined },
    { ...ui, code: "overlay", presentation: "overlay", detachable: undefined },
  ];
  manifest.permissions = ["screen:capture"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const html =
    '<!doctype html><html><head><script src="./first.js"></script><link rel="stylesheet" href="./theme.css"></head><body><textarea aria-label="草稿"></textarea><script type="module" src="./theme.mjs"></script></body></html>';
  for (const name of ["index.html", "settings.html"])
    await writeFile(join(path, "dist", name), html);
  await writeFile(join(path, "dist/theme.css"), "body { background-color: var(--background); }");
  await writeFile(
    join(path, "dist/first.js"),
    `
    globalThis.readTheme = () => {
      const root = document.documentElement;
      const declarations = document.querySelector('style[data-sol-host-theme]')?.sheet?.cssRules[0]?.style;
      const computed = getComputedStyle(root);
      const names = Array.from(declarations ?? []).filter(name => name.startsWith('--'));
      return {
        dark: root.classList.contains('dark'),
        background: getComputedStyle(document.body ?? root).backgroundColor,
        tokens: Object.fromEntries(names.map(name => [name, computed.getPropertyValue(name).trim()])),
        rawTokens: Object.fromEntries(names.map(name => [name, declarations.getPropertyValue(name).trim()])),
      };
    };
    globalThis.first = readTheme();
    requestAnimationFrame(() => globalThis.firstPaint = readTheme());
  `,
  );
  await writeFile(
    join(path, "dist/theme.mjs"),
    `
    import { sol } from './sdk.mjs';
    globalThis.ctx = null; globalThis.enters = 0; globalThis.themeEvents = [];
    sol.lifecycle.onEnter(context => { globalThis.ctx = context; globalThis.enters++; });
    sol.host.onThemeChange(theme => globalThis.themeEvents.push(theme));
    sol.commands.ready();
  `,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
}
async function open(page: Page, native: NativeSession, code = "inspect") {
  const session = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:${code}` },
  });
  let content: Page | undefined;
  await expect
    .poll(async () => {
      for (const view of allPages(native).filter((view) =>
        view.url().includes(`${pluginId}/dist/index.html`),
      )) {
        if (
          await view.evaluate((id) => (globalThis as any).ctx?.sessionId === id, session.sessionId)
        ) {
          content = view;
          return true;
        }
      }
      return false;
    })
    .toBe(true);
  return { ...session, content: content! };
}
let sequence = 0;
const info = (page: Page) =>
  invoke<{ ok: boolean; result: { theme: { appearance: string; reducedMotion: boolean } } }>(
    page,
    "plugin_bridge",
    {
      request: { requestId: `theme-${++sequence}`, method: "host.getInfo", params: {} },
    },
  );

async function backdrop(view: Page, path: string): Promise<string> {
  const previous = await view.evaluate(() => {
    const root = document.documentElement;
    const previous = {
      background: root.style.backgroundColor,
      body: document.body.style.backgroundColor,
      scheme: root.style.colorScheme,
    };
    root.style.backgroundColor = "transparent";
    document.body.style.backgroundColor = "transparent";
    root.style.colorScheme = "normal";
    return previous;
  });
  try {
    let pixel: string;
    try {
      await view.screenshot({ path, omitBackground: true, timeout: 5_000 });
      pixel = powershell(
        `Add-Type -AssemblyName System.Drawing; $taskBitmap = [System.Drawing.Bitmap]::new('${path.replace(/'/g, "''")}'); try { $taskPixel = $taskBitmap.GetPixel(5, 5); "$($taskPixel.A)" } finally { $taskBitmap.Dispose() }`,
      );
    } catch {
      pixel = await view.evaluate(() => {
        const transparent = (value: string) =>
          value === "transparent" || /^rgba\(0, 0, 0, 0\)$/.test(value);
        return transparent(getComputedStyle(document.documentElement).backgroundColor) &&
          transparent(getComputedStyle(document.body).backgroundColor)
          ? "0"
          : "1";
      });
    }
    return pixel;
  } finally {
    await view.evaluate((previous) => {
      document.documentElement.style.backgroundColor = previous.background;
      document.body.style.backgroundColor = previous.body;
      document.documentElement.style.colorScheme = previous.scheme;
    }, previous);
  }
}

async function hostBackground(page: Page): Promise<string> {
  return page.evaluate(() => {
    const sample = document.createElement("div");
    sample.style.backgroundColor = "var(--background)";
    document.body.append(sample);
    const background = getComputedStyle(sample).backgroundColor;
    sample.remove();
    return background;
  });
}

for (const theme of ["light", "dark"] as const) {
  test(`${theme} 页面入口前注入完整共享令牌，首个绘制正确且内容底层透明`, async ({
    page,
    native,
  }) => {
    await install(page, native);
    await save(page, { theme });
    const session = await open(page, native);
    const expected = {
      dark: theme === "dark",
      background: await hostBackground(page),
    };
    const first = await session.content.evaluate(() => (globalThis as any).first);
    expect(first.dark).toBe(expected.dark);
    await expect
      .poll(() => session.content.evaluate(() => (globalThis as any).firstPaint))
      .toMatchObject(expected);
    expect(Object.keys(first.tokens).length).toBeGreaterThan(80);
    const comparisons = await page.evaluate(
      ({
        tokens,
        rawTokens,
      }: {
        tokens: Record<string, string>;
        rawTokens: Record<string, string>;
      }) => {
        const style = getComputedStyle(document.documentElement);
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 1;
        const context = canvas.getContext("2d")!;
        const color = (value: string) => {
          context.clearRect(0, 0, 1, 1);
          context.fillStyle = value;
          context.fillRect(0, 0, 1, 1);
          return Array.from(context.getImageData(0, 0, 1, 1).data);
        };
        const normalize = (name: string, value: string) => {
          const element = document.createElement("div");
          if (name.startsWith("--font")) {
            element.style.fontFamily = value;
            return element.style.fontFamily;
          }
          if (name.includes("shadow") || name === "--specular-top") {
            element.style.boxShadow = value;
            return element.style.boxShadow.replace(
              /rgba?\([^)]*\)|#[0-9a-f]{3,8}\b|oklch\([^)]*\)/gi,
              (token) => {
                const [r, g, b, a] = color(token);
                return `rgba(${r},${g},${b},${a})`;
              },
            );
          }
          if (name.includes("easing")) {
            element.style.transitionTimingFunction = value;
            return element.style.transitionTimingFunction;
          }
          if (name.includes("duration") || name === "--motion-fast") {
            const match = /^([\d.]+)(ms|s)$/.exec(value.trim());
            return match ? `${Number(match[1]) * (match[2] === "s" ? 1000 : 1)}ms` : value;
          }
          element.style.left = value;
          return element.style.left || value.replace(/\s+/g, " ");
        };
        return Object.entries(tokens)
          .filter(([name]) => !rawTokens[name]?.includes("var("))
          .map(([name, value]) => {
            const expected = style.getPropertyValue(name).trim();
            return CSS.supports("color", value) && CSS.supports("color", expected)
              ? { name, actual: color(value), expected: color(expected) }
              : { name, actual: normalize(name, value), expected: normalize(name, expected) };
          });
      },
      { tokens: first.tokens, rawTokens: first.rawTokens },
    );
    for (const { name, actual, expected: host } of comparisons) {
      // CSS 构建会压缩色值和量化 alpha，比较实际通道，允许一个 8 位步长。
      if (Array.isArray(actual) && Array.isArray(host))
        actual.forEach((channel, index) =>
          expect(Math.abs(channel - host[index]!), name).toBeLessThanOrEqual(1),
        );
      else expect(actual, name).toBe(host);
    }
    expect((await info(session.content)).result.theme.appearance).toBe(theme);
    const pixel = await backdrop(session.content, join(native.root, `background-${theme}.png`));
    expect(pixel).toBe("0");
  });
}

test("切换主题和动画同步所有 UI，保留分离、隐藏页面与设置页草稿", async ({ page, native }) => {
  await install(page, native);
  await save(page, { theme: "light", animationsEnabled: true });
  const embedded = await open(page, native);
  const detached = await open(page, native, "detached");
  const overlay = await open(page, native, "overlay");
  await invoke(page, "plugins_settings_open", { pluginId });
  let settings: Page | undefined;
  await expect
    .poll(() => {
      settings = allPages(native).find((view) =>
        view.url().includes(`${pluginId}/dist/settings.html`),
      );
      return !!settings;
    })
    .toBe(true);
  const views = [embedded.content, detached.content, overlay.content, settings!];
  for (const view of views)
    await view.getByRole("textbox", { name: "草稿" }).fill("未保存的主题草稿");
  const owner = allPages(native).find((view) =>
    view.url().includes(`sessionId=${detached.sessionId}`),
  )!;
  await invoke(owner, "plugin_control", { sessionId: detached.sessionId, action: "hide" });
  await save(page, { theme: "dark", animationsEnabled: false });
  const background = await hostBackground(page);
  for (const view of views) {
    await expect
      .poll(() => view.evaluate(() => (globalThis as any).readTheme()))
      .toMatchObject({ dark: true, background });
    await expect
      .poll(() => view.evaluate(() => (globalThis as any).themeEvents))
      .toEqual([{ appearance: "dark", reducedMotion: true, fontScale: 1 }]);
    await expect(view.getByRole("textbox", { name: "草稿" })).toHaveValue("未保存的主题草稿");
    expect((await info(view)).result.theme).toMatchObject({
      appearance: "dark",
      reducedMotion: true,
    });
  }
  await save(page, { animationsEnabled: true });
  for (const view of views)
    await expect.poll(() => view.evaluate(() => (globalThis as any).themeEvents.length)).toBe(2);
  await save(page, { theme: "system" });
  const systemTheme = await invoke<string>(page, "plugin:window|theme", { label: "main" });
  for (const view of views) {
    await expect.poll(async () => (await info(view)).result.theme.appearance).toBe(systemTheme);
    expect(await view.evaluate(() => (globalThis as any).ctx?.invocationId)).toBe(
      view === settings
        ? undefined
        : [embedded, detached, overlay].find((session) => session.content === view)?.invocationId,
    );
  }
});

test("隐藏预创建页接收最新主题，首次进入沿用页面且不重复 onEnter", async ({ page, native }) => {
  await install(page, native);
  await save(page, {
    theme: "dark",
    pluginPreferences: { [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, launchAtStartup: true } },
  });
  const host = await native.restart();
  let preload: Page | undefined;
  await expect
    .poll(() => {
      preload = allPages(native).find((view) => view.url().includes(`${pluginId}/dist/index.html`));
      return !!preload;
    })
    .toBe(true);
  await expect.poll(() => preload!.evaluate(() => (globalThis as any).first?.dark)).toBe(true);
  await save(host, { theme: "light" });
  await expect
    .poll(() => preload!.evaluate(() => (globalThis as any).readTheme().dark))
    .toBe(false);
  expect(await preload!.evaluate(() => (globalThis as any).enters)).toBe(0);
  const session = await open(host, native);
  expect(session.content).toBe(preload);
  expect(await session.content.evaluate(() => (globalThis as any).enters)).toBe(1);
  expect((await info(session.content)).result.theme.appearance).toBe("light");
});
