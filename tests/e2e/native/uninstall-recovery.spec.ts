import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { join, toNamespacedPath } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import type { PluginInstallDraft, PluginSummary } from "@sol/core";
import {
  expect,
  invoke,
  lockConfiguration,
  nativeSettings,
  test,
  type NativeSession,
} from "../support/native-host";
import type { Page } from "@playwright/test";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const credentialHelper = fileURLToPath(
  new URL("../../fixtures/test-credentials.ps1", import.meta.url),
);
const pluginId = "com.sol.test-credentials";
const field = "service.token";
const secret = "uninstall-fixture-key-仅测试";
const configFile = (root: string) => join(root, "plugin-settings", `${pluginId}.json`);
const journalFile = (root: string) => join(root, "plugin-settings", `.${pluginId}.uninstall`);
const summary = async (page: Page) =>
  (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId);
const uninstall = (page: Page, removeData = true) =>
  invoke(page, "plugins_uninstall", { pluginId, removeData });

async function credentials(root: string, remove = false) {
  const namespace = createHash("sha256")
    .update(toNamespacedPath(await realpath(root)).toLowerCase())
    .digest("hex");
  return Number(
    execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        credentialHelper,
        "-Prefix",
        `Sol/plugins/${namespace}/${pluginId}/`,
        ...(remove ? ["-Remove"] : []),
      ],
      { windowsHide: true, encoding: "utf8", timeout: 15000 },
    ).trim(),
  );
}

test.afterEach(async ({ native }) => {
  await credentials(native.root, true);
});

async function install(native: NativeSession) {
  const path = join(native.root, "uninstall-package");
  await mkdir(path);
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifestFile = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestFile, "utf8"));
  manifest.id = pluginId;
  manifest.name = "卸载恢复测试";
  manifest.permissions = [];
  manifest.settingsSchema.fields.push({
    key: "service",
    type: "object",
    fields: [{ key: "token", type: "password" }],
  });
  await writeFile(manifestFile, JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(native.page, "plugins_prepare", { path });
  await invoke(native.page, "plugins_install", { token: draft.token, permissions: [] });
  await invoke(native.page, "plugins_secret", { pluginId, field, action: "set", value: secret });
  const db = new DatabaseSync(join(native.root, "sol.db"));
  db.prepare("INSERT INTO plugin_storage(plugin_id,key,value_json) VALUES(?, 'saved', ?)").run(
    pluginId,
    JSON.stringify({ value: "保留用户数据" }),
  );
  db.close();
  return path;
}

test("真实数据库拒绝卸载时恢复代码、配置、KV 和凭据，重试清除成功", async ({ page, native }) => {
  await install(native);
  const before = await summary(page);
  const bytes = await readFile(configFile(native.root));
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.exec(
      `CREATE TRIGGER reject_uninstall BEFORE DELETE ON installed_plugin WHEN OLD.id='${pluginId}' BEGIN SELECT RAISE(ABORT,'test uninstall failure'); END`,
    );
    await expect(uninstall(page)).rejects.toMatchObject({ code: "IO_ERROR" });
    expect(await summary(page)).toEqual(before);
    expect(await readFile(configFile(native.root))).toEqual(bytes);
    expect(await credentials(native.root)).toBe(1);
    expect(
      db.prepare("SELECT value_json FROM plugin_storage WHERE plugin_id=?").get(pluginId),
    ).toBeDefined();
    await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
    expect(
      await readFile(join(native.root, "plugins", pluginId, "0.1.0", "sol.plugin.json")),
    ).toBeDefined();
    db.exec("DROP TRIGGER reject_uninstall");
    await uninstall(page);
    expect(await summary(page)).toBeUndefined();
    expect(await credentials(native.root)).toBe(0);
    expect(
      db.prepare("SELECT value_json FROM plugin_storage WHERE plugin_id=?").get(pluginId),
    ).toBeUndefined();
    await expect(readFile(configFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  } finally {
    db.close();
  }
});

test("数据库提交后配置占用保留待卸载项，管理页可继续清理且不重新安装", async ({ page, native }) => {
  const path = await install(native);
  const release = await lockConfiguration(native.root, configFile(native.root));
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    await expect(uninstall(page)).rejects.toMatchObject({ code: "IO_ERROR" });
    expect(db.prepare("SELECT id FROM installed_plugin WHERE id=?").get(pluginId)).toBeUndefined();
    expect((await summary(page))?.uninstallPending).toMatchObject({ removeData: true });
    expect((await summary(page))?.commands).toEqual([]);
    const log = await readFile(journalFile(native.root), "utf8");
    expect(log).not.toContain(secret);
    expect(log).not.toContain("secretRefs");
    expect(log).not.toContain("保留用户数据");
    await expect(invoke(page, "plugins_prepare", { path })).rejects.toMatchObject({
      code: "CONFLICT",
    });
    await expect(invoke(page, "plugins_enable", { pluginId, enabled: true })).rejects.toMatchObject(
      { code: "CONFLICT" },
    );
    await expect(uninstall(page, false)).rejects.toMatchObject({ code: "CONFLICT" });
    await invoke(page, "commands_run", { commandId: "sol:plugins" });
    await page
      .getByRole("complementary", { name: "插件列表", exact: true })
      .getByRole("button", { name: "卸载恢复测试", exact: true })
      .click();
    await expect(page.getByRole("button", { name: "继续卸载", exact: true })).toBeVisible();
  } finally {
    await release();
    db.close();
  }
  await page.getByRole("button", { name: "继续卸载", exact: true }).click();
  await expect.poll(() => summary(page)).toBeUndefined();
  await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  await expect(readFile(configFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  expect(await credentials(native.root)).toBe(0);
});

test("损坏卸载日志阻止清理和安装，修复后重启完成原清除选项", async ({ page, native }) => {
  const path = await install(native);
  const release = await lockConfiguration(native.root, configFile(native.root));
  let log = "";
  try {
    await expect(uninstall(page)).rejects.toMatchObject({ code: "IO_ERROR" });
    log = await readFile(journalFile(native.root), "utf8");
  } finally {
    await release();
  }
  const document = JSON.parse(log);
  document.token = "../unrelated";
  await writeFile(journalFile(native.root), JSON.stringify(document));
  const bytes = await readFile(configFile(native.root));
  const previous = JSON.parse(bytes.toString());
  const activationFile = join(native.root, "plugin-settings", `.${pluginId}.activation`);
  const activation = JSON.stringify({
    directory: "0.2.0",
    upgrade: {
      previous,
      document: {
        ...previous,
        revision: previous.revision + 1,
      },
    },
  });
  await writeFile(activationFile, activation);
  const host = await native.restart();
  expect((await summary(host))?.uninstallPending?.error).toContain("无效");
  expect(await readFile(configFile(native.root))).toEqual(bytes);
  expect(await readFile(journalFile(native.root), "utf8")).toBe(JSON.stringify(document));
  expect(await readFile(activationFile, "utf8")).toBe(activation);
  await expect(invoke(host, "plugins_prepare", { path })).rejects.toMatchObject({
    code: "CONFLICT",
  });
  const settings = await nativeSettings(host);
  await invoke(host, "settings_save", {
    request: { value: { ...settings.value, theme: "dark" }, expectedRevision: settings.revision },
  });
  await writeFile(journalFile(native.root), log);
  await rm(activationFile);
  const recovered = await native.restart();
  expect(await summary(recovered)).toBeUndefined();
  await expect(readFile(configFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  expect(await credentials(native.root)).toBe(0);
});
