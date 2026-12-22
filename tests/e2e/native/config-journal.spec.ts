import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import type { PluginInstallDraft, PluginSummary } from "@sol/core";
import type { Page } from "@playwright/test";
import {
  expect,
  invoke,
  lockConfiguration,
  nativeSettings,
  powershell,
  test,
  type NativeSession,
} from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const itemKey = `plugin:${pluginId}:settings`;
const configFile = (root: string) => join(root, "data/settings", `${pluginId}.json`);
const entries = [{ id: "stable", name: "原有动态指令" }];
const snapshot = async (page: Page) =>
  (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId)!;
const pending = (db: DatabaseSync, key: string) =>
  db.prepare("SELECT config_json FROM config_write_journal WHERE item_key=?").get(key);

async function install(native: NativeSession) {
  const path = join(native.root, "journal-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const file = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(file, "utf8"));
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
    },
  ];
  await writeFile(file, JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(native.page, "plugins_prepare", { path });
  await invoke(native.page, "plugins_install", { token: draft.token, permissions: [] });
  // 字段 DSL 的 list 没有默认值，安装后显式写入初始动态指令配置。
  await invoke(native.page, "plugins_settings_save", {
    pluginId,
    values: { prefix: "", entries },
    expectedRevision: (await snapshot(native.page)).settings.revision,
  });
  return path;
}

test("宿主设置替换失败不发布快照，解除占用后恢复原目标并拒绝旧 revision", async ({
  page,
  native,
}) => {
  const before = await nativeSettings(page);
  const file = join(native.root, "settings.json");
  const bytes = await readFile(file);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  const release = await lockConfiguration(native.root, file);
  try {
    await expect(
      invoke(page, "settings_save", {
        request: {
          value: { ...before.value, theme: "dark", alwaysOnTop: true },
          expectedRevision: before.revision,
        },
      }),
    ).rejects.toMatchObject({ code: "settings_io" });
    expect((await nativeSettings(page)).revision).toBe(before.revision);
    expect(await invoke<boolean>(page, "plugin:window|is_always_on_top", { label: "main" })).toBe(
      before.value.alwaysOnTop,
    );
    expect(await readFile(file)).toEqual(bytes);
    expect(JSON.parse(pending(db, "settings")!.config_json as string)).toMatchObject({
      revision: before.revision + 1,
      values: { theme: "dark", alwaysOnTop: true },
    });
  } finally {
    await release();
  }
  await expect(
    invoke(page, "settings_save", {
      request: { value: { ...before.value, theme: "light" }, expectedRevision: before.revision },
    }),
  ).rejects.toMatchObject({ code: "settings_conflict" });
  expect(await nativeSettings(page)).toMatchObject({
    revision: before.revision + 1,
    value: { theme: "dark", alwaysOnTop: true },
  });
  expect(pending(db, "settings")).toBeUndefined();
  expect(await invoke<boolean>(page, "plugin:window|is_always_on_top", { label: "main" })).toBe(
    true,
  );
  db.close();
  const host = await native.restart();
  expect(await nativeSettings(host)).toMatchObject({
    revision: before.revision + 1,
    value: { theme: "dark" },
  });
});

test("插件配置替换失败保持原候选，恢复后同时刷新动态指令且只递增一次", async ({ page, native }) => {
  const path = await install(native);
  const before = await snapshot(page);
  const file = configFile(native.root);
  const bytes = await readFile(file);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  const release = await lockConfiguration(native.root, file);
  const values = { prefix: "待恢复", entries: [{ id: "stable", name: "恢复后的动态指令" }] };
  try {
    await expect(
      invoke(page, "plugins_settings_save", {
        pluginId,
        values,
        expectedRevision: before.settings.revision,
      }),
    ).rejects.toMatchObject({ code: "IO_ERROR" });
    expect((await snapshot(page)).settings).toEqual(before.settings);
    expect(
      (await snapshot(page)).commands.find((command) => command.variantId === "stable")?.name,
    ).toBe("原有动态指令");
    expect(await readFile(file)).toEqual(bytes);
    expect(pending(db, itemKey)).toBeDefined();
    await expect(invoke(page, "plugins_prepare", { path })).rejects.toMatchObject({
      code: "CONFLICT",
    });
    await expect(
      invoke(page, "plugins_uninstall", { pluginId, removeData: true }),
    ).rejects.toMatchObject({ code: "CONFLICT" });
  } finally {
    await release();
  }
  await expect
    .poll(async () => {
      try {
        await invoke(page, "plugins_settings_save", {
          pluginId,
          values: { ...values, prefix: "旧草稿不能覆盖" },
          expectedRevision: before.settings.revision,
        });
        return null;
      } catch (error) {
        return error;
      }
    })
    .toMatchObject({ code: "CONFLICT", message: "插件配置已变更，请重新读取" });
  expect((await snapshot(page)).settings).toEqual({
    revision: before.settings.revision + 1,
    values,
  });
  expect(
    (await snapshot(page)).commands.find((command) => command.variantId === "stable")?.name,
  ).toBe("恢复后的动态指令");
  expect(pending(db, itemKey)).toBeUndefined();
  db.close();
  const host = await native.restart();
  expect((await snapshot(host)).settings).toEqual({
    revision: before.settings.revision + 1,
    values,
  });
});

test("启动时无法确认设置不发布待提交文件，修复数据库后恢复同一 revision", async ({
  page,
  native,
}) => {
  const before = await nativeSettings(page);
  const registration = () =>
    powershell(
      "$key = Get-Item 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -ErrorAction SilentlyContinue; if ($key) { $key.GetValue('Sol') }",
    );
  const originalRegistration = registration();
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.exec(
      "CREATE TRIGGER reject_settings_confirm BEFORE DELETE ON config_write_journal WHEN OLD.item_key='settings' BEGIN SELECT RAISE(ABORT,'test settings confirmation'); END",
    );
    await expect(
      invoke(page, "settings_save", {
        request: {
          value: { ...before.value, theme: "dark", alwaysOnTop: true },
          expectedRevision: before.revision,
        },
      }),
    ).rejects.toMatchObject({ code: "settings_io" });
    const host = await native.restart();
    const blocked = await nativeSettings(host);
    expect(blocked.revision).toBe(0);
    expect(blocked.diagnostics).toContainEqual(
      expect.objectContaining({ code: "settings_recovery" }),
    );
    expect(pending(db, "settings")).toBeDefined();
    expect(JSON.parse(await readFile(join(native.root, "settings.json"), "utf8"))).toMatchObject({
      revision: before.revision + 1,
      values: { theme: "dark", alwaysOnTop: true },
    });
    expect(await invoke<boolean>(host, "plugin:window|is_always_on_top", { label: "main" })).toBe(
      false,
    );
    db.exec("DROP TRIGGER reject_settings_confirm");
    await expect(
      invoke(host, "settings_save", {
        request: {
          value: { ...before.value, theme: "light" },
          expectedRevision: blocked.revision,
        },
      }),
    ).rejects.toMatchObject({ code: "settings_conflict" });
    expect(await nativeSettings(host)).toMatchObject({
      revision: before.revision + 1,
      value: { theme: "dark", alwaysOnTop: true },
    });
    expect(pending(db, "settings")).toBeUndefined();
    expect(registration()).toBe(originalRegistration);
  } finally {
    db.exec("DROP TRIGGER IF EXISTS reject_settings_confirm");
    db.close();
  }
});

test("真实 SQLite 确认失败不发布已替换文件，终止宿主后启动向前恢复同一目标", async ({
  page,
  native,
}) => {
  await install(native);
  const before = await snapshot(page);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  const values = { prefix: "确认待恢复", entries };
  try {
    db.exec(`CREATE TRIGGER reject_config_confirm BEFORE DELETE ON config_write_journal
      WHEN OLD.item_key='${itemKey}' BEGIN SELECT RAISE(ABORT,'test confirmation failure'); END`);
    await expect(
      invoke(page, "plugins_settings_save", {
        pluginId,
        values,
        expectedRevision: before.settings.revision,
      }),
    ).rejects.toMatchObject({ code: "IO_ERROR" });
    expect((await snapshot(page)).settings).toEqual(before.settings);
    expect(JSON.parse(await readFile(configFile(native.root), "utf8"))).toMatchObject({
      revision: before.settings.revision + 1,
      values,
    });
    expect(pending(db, itemKey)).toBeDefined();
    await native.terminate();
    db.exec("DROP TRIGGER reject_config_confirm");
  } finally {
    db.close();
  }
  const host = await native.restart();
  expect((await snapshot(host)).settings).toEqual({
    revision: before.settings.revision + 1,
    values,
  });
  const reopened = new DatabaseSync(join(native.root, "sol.db"));
  expect(pending(reopened, itemKey)).toBeUndefined();
  reopened.close();
});

test("损坏日志阻止恢复但保留原文件，其他插件和宿主设置仍可用", async ({ page, native }) => {
  await install(native);
  const file = configFile(native.root);
  const bytes = await readFile(file);
  const db = new DatabaseSync(join(native.root, "sol.db"));
  const invalid = JSON.parse(bytes.toString());
  invalid.revision += 1;
  invalid.values.entries = [
    { id: "duplicate", name: "第一条" },
    { id: "duplicate", name: "第二条" },
  ];
  try {
    db.prepare("INSERT INTO config_write_journal(item_key,config_json) VALUES(?,?)").run(
      itemKey,
      JSON.stringify(invalid),
    );
    await expect(
      invoke(page, "plugins_settings_save", {
        pluginId,
        values: { prefix: "", entries },
        expectedRevision: invalid.revision - 1,
      }),
    ).rejects.toMatchObject({ code: "INVALID_ARGUMENT" });
    expect(await readFile(file)).toEqual(bytes);
    expect(pending(db, itemKey)).toBeDefined();
    const settings = await nativeSettings(page);
    await invoke(page, "settings_save", {
      request: {
        value: { ...settings.value, theme: "dark" },
        expectedRevision: settings.revision,
      },
    });
    expect(
      (await invoke<PluginSummary[]>(page, "plugins_list")).some(
        (plugin) => plugin.id === pluginId,
      ),
    ).toBe(true);
  } finally {
    db.close();
  }
  const host = await native.restart();
  expect(await readFile(file)).toEqual(bytes);
  const blocked = (await invoke<PluginSummary[]>(host, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  );
  expect(blocked).toMatchObject({
    enabled: false,
    commands: [],
    broken: { code: "INVALID_ARGUMENT" },
  });
  expect((await nativeSettings(host)).value.theme).toBe("dark");
});
