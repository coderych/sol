import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile, rename, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import type { HostSettingsSnapshot } from "@sol/core";
import { expect, invoke, nativeSettings, powershell, test } from "../support/native-host";
import { openSettings } from "../support/ui";
import type { Page } from "@playwright/test";

async function save(page: Page) {
  const current = await nativeSettings(page);
  return invoke<HostSettingsSnapshot>(page, "settings_save", {
    request: { value: current.value, expectedRevision: current.revision },
  });
}

async function document(root: string) {
  return JSON.parse(await readFile(join(root, "settings.json"), "utf8"));
}

test("手动原子替换宿主设置同步快照和原生层级，自写与重启不再次递增", async ({ page, native }) => {
  const before = await save(page);
  const edited = await document(native.root);
  edited.values.theme = "dark";
  edited.values.placeholder = "外部编辑生效";
  edited.values.alwaysOnTop = true;
  const temporary = join(native.root, "editor.tmp");
  await writeFile(temporary, `\uFEFF${JSON.stringify(edited)}`);
  await rename(temporary, join(native.root, "settings.json"));
  await expect
    .poll(() => nativeSettings(page))
    .toMatchObject({
      revision: before.revision + 1,
      value: { theme: "dark", placeholder: "外部编辑生效", alwaysOnTop: true },
    });
  expect(await invoke<boolean>(page, "plugin:window|is_always_on_top", { label: "main" })).toBe(
    true,
  );
  await expect(page.locator("html")).toHaveClass(/dark/);
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toHaveAttribute(
    "placeholder",
    "外部编辑生效",
  );
  expect((await document(native.root)).revision).toBe(before.revision + 1);
  // 等待监听自身原子替换产生的事件，确认没有保存循环。
  await page.waitForTimeout(1200);
  expect((await nativeSettings(page)).revision).toBe(before.revision + 1);
  const host = await native.restart();
  expect(await nativeSettings(host)).toMatchObject({
    revision: before.revision + 1,
    value: { theme: "dark", placeholder: "外部编辑生效", alwaysOnTop: true },
  });
});

test("手动编辑广播到分离设置窗口，旧窗口 revision 不能覆盖", async ({ page, native }) => {
  const before = await save(page);
  await openSettings(page);
  const opened = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const detached = await opened;
  await expect(detached.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
  const edited = await document(native.root);
  edited.values.theme = "dark";
  edited.values.placeholder = "两个窗口同一快照";
  await writeFile(join(native.root, "settings.json"), JSON.stringify(edited));
  for (const view of [page, detached]) {
    await expect
      .poll(() => nativeSettings(view))
      .toMatchObject({
        revision: before.revision + 1,
        value: { theme: "dark", placeholder: "两个窗口同一快照" },
      });
    await expect(view.locator("html")).toHaveClass(/dark/);
  }
  await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toHaveAttribute(
    "placeholder",
    "两个窗口同一快照",
  );
  await expect(
    invoke(detached, "settings_save", {
      request: { value: { ...before.value, theme: "light" }, expectedRevision: before.revision },
    }),
  ).rejects.toMatchObject({ code: "settings_conflict" });
  expect((await document(native.root)).revision).toBe(before.revision + 1);
});

test("非法编辑和删除保留有效快照及原文件，重建后监听恢复", async ({ page, native }) => {
  const before = await save(page);
  const file = join(native.root, "settings.json");
  const valid = await document(native.root);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    const invalid = { ...valid, values: { ...valid.values, maxResults: 101, theme: "dark" } };
    const bytes = JSON.stringify(invalid);
    await writeFile(file, bytes);
    await expect
      .poll(async () => (await nativeSettings(page)).diagnostics)
      .toEqual([
        expect.objectContaining({
          code: "settings_external",
          message: expect.stringContaining("maxResults"),
        }),
      ]);
    expect((await nativeSettings(page)).value).toEqual(before.value);
    expect((await nativeSettings(page)).revision).toBe(before.revision);
    expect(await readFile(file, "utf8")).toBe(bytes);
    expect(
      db.prepare("SELECT * FROM config_write_journal WHERE item_key='settings'").get(),
    ).toBeUndefined();
    await expect(
      invoke(page, "settings_save", {
        request: { value: before.value, expectedRevision: before.revision },
      }),
    ).rejects.toMatchObject({ code: "settings_invalid" });
    expect(await readFile(file, "utf8")).toBe(bytes);
    await writeFile(file, "{broken-json");
    await expect
      .poll(async () => (await nativeSettings(page)).diagnostics[0]?.message)
      .toContain("JSON 无效");
    expect(await readFile(file, "utf8")).toBe("{broken-json");
    await rm(file);
    await expect
      .poll(async () => (await nativeSettings(page)).diagnostics[0]?.message)
      .toContain("已移除");
    expect((await nativeSettings(page)).value).toEqual(before.value);
    valid.values.theme = "dark";
    await writeFile(file, JSON.stringify(valid));
    await expect
      .poll(() => nativeSettings(page))
      .toMatchObject({
        revision: before.revision + 1,
        value: { theme: "dark" },
        diagnostics: [],
      });
  } finally {
    db.close();
  }
});

test("防抖期间旧窗口保存先接收手动编辑，旧 revision 不能覆盖", async ({ page, native }) => {
  const before = await save(page);
  const edited = await document(native.root);
  edited.revision = before.revision + 4;
  edited.values.theme = "dark";
  edited.values.placeholder = "不能覆盖的外部值";
  await writeFile(join(native.root, "settings.json"), JSON.stringify(edited));
  await expect(
    invoke(page, "settings_save", {
      request: { value: { ...before.value, theme: "light" }, expectedRevision: before.revision },
    }),
  ).rejects.toMatchObject({ code: "settings_conflict" });
  expect(await nativeSettings(page)).toMatchObject({
    revision: before.revision + 5,
    value: { theme: "dark", placeholder: "不能覆盖的外部值" },
  });
  expect((await document(native.root)).revision).toBe(before.revision + 5);
});

test("手动编辑快捷键冲突保留原绑定和候选文件，解除占用后重新编辑生效", async ({ page, native }) => {
  const before = await save(page);
  const file = join(native.root, "settings.json");
  const valid = await document(native.root);
  const helper = fileURLToPath(new URL("../../fixtures/hotkey-owner.ps1", import.meta.url));
  const ready = join(native.root, "hotkey.ready");
  const child = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", helper, "-ReadyPath", ready],
    { windowsHide: true, stdio: "ignore" },
  );
  const exited = once(child, "exit");
  const edited = {
    ...valid,
    values: { ...valid.values, hotkey: "Ctrl+Alt+Shift+F10", alwaysOnTop: true, theme: "dark" },
  };
  try {
    await expect.poll(() => readFile(ready, "utf8").catch(() => null)).toBe("held");
    await writeFile(file, JSON.stringify(edited));
    await expect.poll(async () => (await nativeSettings(page)).diagnostics.length).toBe(1);
    expect((await nativeSettings(page)).value).toEqual(before.value);
    expect((await nativeSettings(page)).revision).toBe(before.revision);
    expect((await nativeSettings(page)).hotkey).toMatchObject({
      registered: true,
      accelerator: before.value.hotkey,
    });
    expect(await invoke<boolean>(page, "plugin:window|is_always_on_top", { label: "main" })).toBe(
      before.value.alwaysOnTop,
    );
    expect(await readFile(file, "utf8")).toBe(JSON.stringify(edited));
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await exited;
  }
  await writeFile(file, JSON.stringify(edited));
  await expect
    .poll(() => nativeSettings(page))
    .toMatchObject({
      revision: before.revision + 1,
      value: { hotkey: "Ctrl+Alt+Shift+F10", alwaysOnTop: true, theme: "dark" },
      diagnostics: [],
    });
  expect(powershell(`& '${helper.replaceAll("'", "''")}' -Probe`)).toBe("held");
});
