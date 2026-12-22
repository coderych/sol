import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft } from "@sol/core";
import { expect, invoke, nativeSettings, test } from "../support/native-host";
import { sendGlobalShortcut, sendInputScript } from "../support/native-keyboard";

const sendMainHotkey = (pid: number) => sendGlobalShortcut(11, pid);

const sendDigits = (digits: string) =>
  sendInputScript(
    Array.from({ length: digits.length }, (_, index) => {
      const vk = digits.charCodeAt(index);
      return `[SolKeyInput]::Key(${vk}, $false); Start-Sleep -Milliseconds 10; [SolKeyInput]::Key(${vk}, $true); Start-Sleep -Milliseconds 10`;
    }).join("\n"),
  );

async function expectLauncherAcceptsOsTyping(page: Page, token: string): Promise<void> {
  const input = page.getByRole("combobox", { name: "搜索应用", exact: true });
  await expect(input).toBeVisible();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await page.waitForTimeout(250);
  sendDigits(token);
  await expect.poll(() => input.inputValue(), { timeout: 2_000 }).toContain(token);
  await input.fill("");
}

test("启动器在打开分离插件、内嵌插件隐藏/分离/销毁及分离设置后重新唤起均可靠聚焦", async ({
  page,
  native,
}) => {
  // 使用默认失焦策略以贴近真实用户行为。
  const snap = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: { value: { ...snap.value, blurPolicy: "always" }, expectedRevision: snap.revision },
  });

  const devPkg = fileURLToPath(new URL("../../../plugins/developer-tools/", import.meta.url));
  const devDraft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: devPkg });
  await invoke(page, "plugins_install", {
    token: devDraft.token,
    permissions: devDraft.permissions,
  });

  const clipPkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const clipDraft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: clipPkg });
  await invoke(page, "plugins_install", {
    token: clipDraft.token,
    permissions: clipDraft.permissions,
  });

  // 1. 直接打开分离窗口插件（presentation: "detached"），再唤起启动器。
  const devRun = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.developer-tools:develop" },
  });
  await expect
    .poll(() =>
      invoke<boolean>(page, "plugin:window|is_visible", {
        label: `plugin-window-${devRun.sessionId}`,
      }),
    )
    .toBe(true);
  await page.waitForTimeout(300);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "11");

  // 2. 打开内嵌插件并分离为独立窗口，聚焦内容页后再唤起启动器，且二次切换仍保持可键入。
  const clipRun = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  await page.waitForTimeout(300);
  await invoke(page, "plugin_control", { sessionId: clipRun.sessionId, action: "detach" });
  const clipLabel = `plugin-window-${clipRun.sessionId}`;
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: clipLabel }))
    .toBe(true);
  const clipContent = native.browser
    .contexts()[0]!
    .pages()
    .find(
      (candidate) =>
        candidate.url().includes("com.sol.clipboard/dist/index.html") && !candidate.isClosed(),
    );
  await clipContent?.click("body").catch(() => undefined);
  await page.waitForTimeout(250);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "22");

  sendMainHotkey(native.pid);
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "23");

  // 3. 停止分离剪贴板后重新内嵌打开：在隐藏主窗、打开分离设置、打开分离插件后唤起启动器，焦点不落入隐藏子 WebView。
  await invoke(page, "plugins_stop", { pluginId: "com.sol.clipboard" });
  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  await page.waitForTimeout(300);
  const embeddedClip = native.browser
    .contexts()[0]!
    .pages()
    .find(
      (candidate) =>
        candidate.url().includes("com.sol.clipboard/dist/index.html") && !candidate.isClosed(),
    );
  await embeddedClip?.click("body").catch(() => undefined);
  await page.waitForTimeout(200);
  await invoke(page, "window_hide");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "31");

  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  await page.waitForTimeout(250);
  await embeddedClip?.click("body").catch(() => undefined);
  await invoke(page, "window_open_settings");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "settings" }))
    .toBe(true);
  await page.waitForTimeout(250);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "32");

  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  await page.waitForTimeout(250);
  await embeddedClip?.click("body").catch(() => undefined);
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.developer-tools:develop" },
  });
  await page.waitForTimeout(300);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "33");

  // 4. 隐藏主窗后销毁内嵌子 WebView（触发 wry Drop），随后唤起启动器及再次经分离插件切回仍可靠聚焦。
  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  await page.waitForTimeout(250);
  await embeddedClip?.click("body").catch(() => undefined);
  await invoke(page, "window_hide");
  await invoke(page, "plugins_stop", { pluginId: "com.sol.clipboard" });
  await page.waitForTimeout(250);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "41");

  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.developer-tools:develop" },
  });
  await page.waitForTimeout(300);
  sendMainHotkey(native.pid);
  await expectLauncherAcceptsOsTyping(page, "42");
});
