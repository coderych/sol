import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft, PluginSummary } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const lockHelper = fileURLToPath(new URL("../../fixtures/config-lock.ps1", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const dynamicId = `${pluginId}:entry:stable`;
const values = { prefix: "已保存", entries: [{ id: "stable", name: "原有指令" }] };
const configFile = (root: string) => join(root, "plugin-settings", `${pluginId}.json`);
const journalFile = (root: string) => join(root, "plugin-settings", `.${pluginId}.activation`);
const document = (root: string) => readFile(configFile(root), "utf8");
const summary = async (page: Page) =>
  (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId)!;
const prepare = (page: Page, path: string) =>
  invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
const activate = (page: Page, token: string) =>
  invoke(page, "plugins_install", { token, permissions: [] });

async function packageFixture(native: NativeSession) {
  const path = join(native.root, "upgrade-package");
  await mkdir(path);
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.settingsSchema.fields.push({
    key: "entries",
    type: "list",
    item: { fields: [{ key: "name", type: "input" }] },
  });
  manifest.commandTemplates = [
    {
      code: "entry",
      type: "script",
      runtime: "dist/actions.js",
      handler: "copyInput",
      itemsSetting: "entries",
      matches: [{ type: "text" }],
      afterSuccess: "keep",
    },
  ];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await prepare(native.page, path);
  await activate(native.page, draft.token);
  await invoke(native.page, "plugins_settings_save", {
    pluginId,
    values,
    expectedRevision: (await summary(native.page)).settings.revision,
  });
  return { path, manifest };
}

async function upgraded(native: NativeSession) {
  const { path, manifest } = await packageFixture(native);
  manifest.version = "0.2.0";
  manifest.settingsSchema.fields.push({
    key: "service",
    type: "object",
    required: true,
    fields: [{ key: "timeout", type: "integer", required: true, value: 10 }],
  });
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  return { path, manifest };
}

async function open(page: Page, native: NativeSession) {
  await invoke(page, "plugins_run", { request: { commandId: `${pluginId}:inspect` } });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((view) => view.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText('"invocationId"');
  return view;
}
let sequence = 0;
const bridge = (view: Page, method: string, params: object) =>
  invoke(view, "plugin_bridge", {
    request: { requestId: `upgrade-${++sequence}`, method, params },
  });

test("升级预览和取消保持原文件，兼容升级保留 KV、动态 ID、偏好并只递增一次 revision", async ({
  page,
  native,
}) => {
  const { path } = await upgraded(native);
  const view = await open(page, native);
  expect(
    await bridge(view, "storage.set", { key: "retained", value: { saved: true } }),
  ).toMatchObject({ ok: true });
  const settings = await nativeSettings(page);
  const preference = { [dynamicId]: { enabled: false } };
  const quickActions = [
    {
      id: "upgrade-binding",
      kind: "command" as const,
      commandId: dynamicId,
      target: null,
      query: "saved query",
      accelerator: "Ctrl+Alt+Shift+F10",
      enabled: false,
      title: "原有快捷键",
    },
  ];
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...settings.value,
        commandPreferences: preference,
        quickActions,
      },
      expectedRevision: settings.revision,
    },
  });
  const before = await document(native.root);
  const draft = await prepare(page, path);
  expect(await document(native.root)).toBe(before);
  expect((await summary(page)).version).toBe("0.1.0");
  await invoke(page, "plugins_discard", { token: draft.token });
  expect(await document(native.root)).toBe(before);
  const next = await prepare(page, path);
  await activate(page, next.token);
  const after = JSON.parse(await document(native.root));
  expect(after).toMatchObject({
    revision: JSON.parse(before).revision + 1,
    values: { ...values, service: { timeout: 10 } },
  });
  expect((await summary(page)).commands.map((command) => command.id)).toContain(dynamicId);
  expect((await nativeSettings(page)).value.commandPreferences).toEqual(preference);
  expect((await nativeSettings(page)).value.quickActions).toEqual(quickActions);
  const host = await native.restart();
  expect(await document(native.root)).toBe(JSON.stringify(after, null, 2));
  expect((await summary(host)).version).toBe("0.2.0");
  expect((await nativeSettings(host)).value.quickActions).toEqual(quickActions);
  const reopened = await open(host, native);
  expect(await bridge(reopened, "storage.get", { key: "retained" })).toMatchObject({
    ok: true,
    result: { saved: true },
  });
  await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
});

test("旧 5 字段配置在加载时按默认值重建为 4 字段并保留安装", async ({ native }) => {
  await packageFixture(native);
  const before = JSON.parse(await document(native.root));
  await native.terminate();
  // 硬切前的配置文档带 settingsVersion 第五个字段，严格读取失败后按默认值重建。
  const legacy = {
    pluginId,
    revision: before.revision,
    values: before.values,
    secretRefs: {},
    settingsVersion: 1,
  };
  await writeFile(configFile(native.root), JSON.stringify(legacy));
  const host = await native.restart();
  const defaults = { prefix: "", entries: [] };
  expect((await summary(host)).settings).toMatchObject({ revision: 0, values: defaults });
  const rebuilt = JSON.parse(await document(native.root));
  expect(Object.keys(rebuilt).sort()).toEqual(["pluginId", "revision", "secretRefs", "values"]);
  expect(rebuilt).toMatchObject({ pluginId, revision: 0, values: defaults, secretRefs: {} });
  await open(host, native);
});

test("已提交激活的遗留日志阻止配置发布，重启只清理日志并保留新包", async ({ page, native }) => {
  const { path } = await upgraded(native);
  const previous = JSON.parse(await document(native.root));
  await activate(page, (await prepare(page, path)).token);
  const committed = JSON.parse(await document(native.root));
  // 模拟 SQLite 已提交、清理恢复日志前中断的文件状态。
  await writeFile(
    journalFile(native.root),
    JSON.stringify({
      directory: "0.2.0",
      upgrade: { previous, document: committed },
    }),
  );
  await writeFile(
    configFile(native.root),
    JSON.stringify({
      ...committed,
      values: { ...committed.values, prefix: "尚待恢复的外部编辑" },
    }),
  );
  await expect.poll(async () => (await summary(page)).settingsError).toContain("插件激活尚待恢复");
  expect((await summary(page)).settings.values).toEqual(committed.values);
  await expect(
    invoke(page, "plugins_settings_save", {
      pluginId,
      values: committed.values,
      expectedRevision: committed.revision,
    }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  await expect(
    invoke(page, "plugins_uninstall", { pluginId, removeData: false }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  await writeFile(configFile(native.root), JSON.stringify(committed));
  const host = await native.restart();
  expect((await summary(host)).version).toBe("0.2.0");
  expect(JSON.parse(await document(native.root))).toEqual(committed);
  expect(await readdir(join(native.root, "plugins", pluginId))).toContain("0.2.0");
  await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  await open(host, native);
});

test("不兼容类型与删除普通字段拒绝预览并保留旧包", async ({ page, native }) => {
  const { path, manifest } = await upgraded(native);
  const before = await document(native.root);
  for (const kind of ["type", "removed"]) {
    const candidate = structuredClone(manifest);
    if (kind === "type") {
      candidate.settingsSchema.fields.find(
        (field: { key: string }) => field.key === "prefix",
      ).type = "number";
    } else {
      candidate.settingsSchema.fields = candidate.settingsSchema.fields.filter(
        (field: { key: string }) => field.key !== "entries",
      );
      candidate.commandTemplates = [];
    }
    await writeFile(join(path, "sol.plugin.json"), JSON.stringify(candidate));
    await expect(prepare(page, path)).rejects.toMatchObject({ code: "INVALID_ARGUMENT" });
    expect(await document(native.root)).toBe(before);
    expect((await summary(page)).version).toBe("0.1.0");
  }
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await activate(page, (await prepare(page, path)).token);
  const host = await native.restart();
  expect((await summary(host)).version).toBe("0.2.0");
  expect((await summary(host)).commands.map((command) => command.id)).toContain(dynamicId);
  await open(host, native);
});

test("预览后保存配置使旧授权草稿失效，禁用插件升级后重启仍禁用", async ({ page, native }) => {
  const { path } = await upgraded(native);
  const draft = await prepare(page, path);
  await invoke(page, "plugins_settings_save", {
    pluginId,
    values: { ...values, prefix: "预览后改动" },
    expectedRevision: (await summary(page)).settings.revision,
  });
  const before = await document(native.root);
  await expect(activate(page, draft.token)).rejects.toMatchObject({ code: "CONFLICT" });
  expect(await document(native.root)).toBe(before);
  expect((await summary(page)).version).toBe("0.1.0");
  await invoke(page, "plugins_enable", { pluginId, enabled: false });
  await activate(page, (await prepare(page, path)).token);
  expect(await summary(page)).toMatchObject({ version: "0.2.0", enabled: false });
  const host = await native.restart();
  expect(await summary(host)).toMatchObject({ version: "0.2.0", enabled: false });
});

test("Windows 配置替换失败不激活新包并保留旧配置", async ({ page, native }) => {
  const { path } = await upgraded(native);
  const before = await document(native.root);
  const draft = await prepare(page, path);
  const helper = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", lockHelper, native.root, configFile(native.root)],
    { windowsHide: true, stdio: "pipe" },
  );
  const exited = once(helper, "exit");
  try {
    await expect
      .poll(() => readFile(join(native.root, "config-locked"), "utf8").catch(() => null))
      .toBe("ready");
    await expect(activate(page, draft.token)).rejects.toMatchObject({ code: "IO_ERROR" });
    expect(await document(native.root)).toBe(before);
    expect((await summary(page)).version).toBe("0.1.0");
    expect(await readdir(join(native.root, "plugins", pluginId))).toEqual(["0.1.0"]);
    await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  } finally {
    await writeFile(join(native.root, "config-unlock"), "unlock");
    await exited;
  }
  await activate(page, (await prepare(page, path)).token);
  expect((await summary(page)).version).toBe("0.2.0");
});

test("真实 SQLite 激活事务失败回滚配置与新包，旧包重启仍可运行", async ({ page, native }) => {
  const { path } = await upgraded(native);
  const before = await document(native.root);
  const draft = await prepare(page, path);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.exec(`CREATE TRIGGER reject_test_upgrade BEFORE UPDATE ON installed_plugin
      WHEN NEW.id = '${pluginId}' BEGIN SELECT RAISE(ABORT, 'test activation failure'); END`);
    await expect(activate(page, draft.token)).rejects.toMatchObject({ code: "IO_ERROR" });
    expect(await document(native.root)).toBe(before);
    expect(
      db.prepare("SELECT version FROM installed_plugin WHERE id = ?").get(pluginId),
    ).toMatchObject({ version: "0.1.0" });
    expect(await readdir(join(native.root, "plugins", pluginId))).toEqual(["0.1.0"]);
    await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  } finally {
    db.exec("DROP TRIGGER IF EXISTS reject_test_upgrade");
    db.close();
  }
  const host = await native.restart();
  expect((await summary(host)).version).toBe("0.1.0");
  await open(host, native);
});

test("终止实际安装进程后启动回滚未提交激活，保留旧 revision 并可重新安装", async ({
  page,
  native,
}) => {
  const { path } = await upgraded(native);
  const before = await document(native.root);
  const draft = await prepare(page, path);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  // 在安装事务开始前持有写锁，配置和恢复日志写入仍可完成。
  db.exec("BEGIN IMMEDIATE");
  const installing = activate(page, draft.token).catch(() => undefined);
  try {
    await expect.poll(() => document(native.root)).not.toBe(before);
    expect(JSON.parse(await readFile(journalFile(native.root), "utf8"))).toMatchObject({
      directory: "0.2.0",
    });
    expect(await readdir(join(native.root, "plugins", pluginId))).toContain("0.2.0");
    await native.terminate();
    await installing;
  } finally {
    db.exec("ROLLBACK");
    db.close();
  }
  const host = await native.restart();
  expect(JSON.parse(await document(native.root))).toEqual(JSON.parse(before));
  expect((await summary(host)).version).toBe("0.1.0");
  expect(await readdir(join(native.root, "plugins", pluginId))).toEqual(["0.1.0"]);
  await expect(readFile(journalFile(native.root))).rejects.toMatchObject({ code: "ENOENT" });
  await open(host, native);
  await activate(host, (await prepare(host, path)).token);
  expect((await summary(host)).version).toBe("0.2.0");
});
