import { execFile, execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import {
  access,
  cp,
  mkdir,
  readFile,
  readdir,
  realpath,
  rename,
  stat,
  writeFile,
} from "node:fs/promises";
import { join, toNamespacedPath } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { DEFAULT_PLUGIN_PREFERENCES } from "@sol/core";
import type {
  BackupPreview,
  BackupStatus,
  PluginInstallDraft,
  PluginSummary,
  RecordingSnapshot,
} from "@sol/core";
import {
  expect,
  invoke,
  lockConfiguration,
  nativeSettings,
  test,
  type NativeSession,
} from "../support/native-host";
import { openSettings } from "../support/ui";
import { redGif } from "../support/recording-assets";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const archiveHelper = fileURLToPath(new URL("../../fixtures/backup-archive.ps1", import.meta.url));
const credentialHelper = fileURLToPath(
  new URL("../../fixtures/test-credentials.ps1", import.meta.url),
);
const pluginId = "com.sol.test-credentials";
const execute = promisify(execFile);
const dialogHelper = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
async function selectBackup(pid: number, path: string) {
  try {
    await execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        dialogHelper,
        "-ProcessId",
        String(pid),
        "-Directory",
        path,
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  } catch (cause) {
    const error = cause as Error & { stdout?: string };
    throw new Error(`${error.message}\n${error.stdout ?? ""}`);
  }
}
function archive(path: string): Record<string, Buffer> {
  const output = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", archiveHelper, "-Path", path],
    { windowsHide: true, encoding: "utf8" },
  );
  return Object.fromEntries(
    Object.entries(JSON.parse(output) as Record<string, string>).map(([name, bytes]) => [
      name,
      Buffer.from(bytes, "base64"),
    ]),
  );
}
function extract(path: string, destination: string) {
  execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      archiveHelper,
      "-Path",
      path,
      "-Destination",
      destination,
    ],
    { windowsHide: true },
  );
}
async function plugin(
  page: NativeSession["page"],
  root: string,
  permissions = ["clipboard:write", "secrets:read"],
) {
  const path = join(root, "backup-package");
  await mkdir(path);
  for (const name of ["assets", "dist", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions.push("secrets:read", "screen:record");
  manifest.settingsSchema.fields.push({ key: "token", type: "password", label: "服务密钥" });
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions,
  });
  return (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!;
}
async function removeCredentials(root: string) {
  const canonical = toNamespacedPath(await realpath(root)).toLowerCase();
  const namespace = createHash("sha256").update(canonical).digest("hex");
  execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      credentialHelper,
      "-Prefix",
      `Sol/plugins/${namespace}/${pluginId}/`,
      "-Remove",
    ],
    { windowsHide: true },
  );
}
test.afterEach(async ({ native }) => {
  await removeCredentials(native.root);
});

test("真实备份包含 WAL 数据与资产，排除凭据和授权；恢复保留本机密钥并在重启切换", async ({
  page,
  native,
}) => {
  const installed = await plugin(page, native.root);
  await invoke(page, "plugins_settings_save", {
    pluginId,
    values: { prefix: "backup" },
    expectedRevision: installed.settings.revision,
  });
  await invoke(page, "plugins_secret", {
    pluginId,
    field: "token",
    action: "set",
    value: "test-key-before",
  });
  const originalConfig = JSON.parse(
    await readFile(join(native.root, `plugin-settings/${pluginId}.json`), "utf8"),
  );
  const db = new DatabaseSync(join(native.root, "sol.db"));
  const assetId = `asset-${crypto.randomUUID()}`;
  const asset = Buffer.from("native backup asset");
  await mkdir(join(native.root, "assets"), { recursive: true });
  await writeFile(join(native.root, "assets", assetId), asset);
  db.prepare("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?,?)").run(
    assetId,
    pluginId,
    assetId,
    "application/octet-stream",
    asset.length,
    createHash("sha256").update(asset).digest("hex"),
    Date.now(),
    null,
    null,
  );
  db.prepare("INSERT INTO plugin_storage VALUES(?,?,?)").run(
    pluginId,
    "backup-data",
    JSON.stringify({ message: "saved data" }),
  );
  db.prepare("INSERT INTO usage_records VALUES(?,?,?,?,?,?)").run(
    "backup-wal",
    "command",
    "WAL record",
    "sol:settings",
    7,
    Date.now(),
  );
  db.prepare("INSERT INTO pinned_records VALUES(?,?,?,?,?,?)").run(
    "backup-pin",
    "command",
    "Backup pin",
    "sol:settings",
    "",
    0,
  );
  const path = join(native.root, "backup.zip");
  try {
    await invoke(page, "backups_export", { path });
    expect(
      (await readdir(join(native.root, ".backup"))).filter((name) => name.startsWith("stage-")),
    ).toEqual([]);
    const entries = archive(path);
    expect(entries[`assets/${assetId}`]).toEqual(asset);
    const config = JSON.parse(entries[`plugin-settings/${pluginId}.json`]!.toString());
    expect(config.values).toEqual({ prefix: "backup" });
    expect(config.secretRefs).toEqual({});
    for (const bytes of Object.values(entries)) {
      expect(bytes.includes(Buffer.from("test-key-before"))).toBe(false);
      expect(bytes.includes(Buffer.from(originalConfig.secretRefs.token))).toBe(false);
    }
    const extracted = join(native.root, "inspect-backup");
    extract(path, extracted);
    const snapshot = new DatabaseSync(join(extracted, "sol.db"), { readOnly: true });
    try {
      expect(
        snapshot.prepare("SELECT use_count FROM usage_records WHERE key='backup-wal'").get(),
      ).toEqual({ use_count: 7 });
      expect(snapshot.prepare("SELECT count(*) AS count FROM plugin_grant").get()).toEqual({
        count: 0,
      });
      expect(snapshot.prepare("SELECT count(*) AS count FROM development_plugin").get()).toEqual({
        count: 0,
      });
    } finally {
      snapshot.close();
    }
  } finally {
    db.close();
  }
  const current = (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!;
  await invoke(page, "plugins_settings_save", {
    pluginId,
    values: { prefix: "new local" },
    expectedRevision: current.settings.revision,
  });
  await invoke(page, "plugins_secret", {
    pluginId,
    field: "token",
    action: "set",
    value: "test-key-after",
  });
  const localConfig = JSON.parse(
    await readFile(join(native.root, `plugin-settings/${pluginId}.json`), "utf8"),
  );
  await invoke(page, "plugins_enable", { pluginId, enabled: false });
  // 基线 fixture 还会自动安装官方插件，预览的插件数等于当前已安装行数。
  const installedCount = (await invoke<PluginSummary[]>(page, "plugins_list")).length;
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  expect(preview).toMatchObject({ plugins: installedCount, assets: 1 });
  expect(
    (await invoke<BackupStatus>(page, "backups_schedule", { token: preview.token })).queued,
  ).toBe(true);
  expect(
    JSON.parse(await readFile(join(native.root, `plugin-settings/${pluginId}.json`), "utf8")).values
      .prefix,
  ).toBe("new local");
  page = await native.restart();
  const report = await invoke<BackupStatus>(page, "backups_status", { cancel: false });
  expect(report.outcome, report.message ?? "恢复结果").toBe("restored");
  expect(await readFile(join(report.snapshotPath!, "database-before.db"))).toBeTruthy();
  const restored = JSON.parse(
    await readFile(join(native.root, `plugin-settings/${pluginId}.json`), "utf8"),
  );
  expect(restored.values).toEqual({ prefix: "backup" });
  expect(restored.secretRefs).toEqual(localConfig.secretRefs);
  expect(restored.revision).toBeGreaterThan(localConfig.revision);
  expect(await invoke(page, "plugins_secret", { pluginId, field: "token", action: "has" })).toBe(
    true,
  );
  const restoredPlugin = (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!;
  expect(restoredPlugin.permissions).toEqual([]);
  const after = new DatabaseSync(join(native.root, "sol.db"));
  try {
    expect(
      after.prepare("SELECT use_count FROM usage_records WHERE key='backup-wal'").get(),
    ).toEqual({ use_count: 7 });
    expect(
      after.prepare("SELECT value_json FROM plugin_storage WHERE key='backup-data'").get(),
    ).toEqual({ value_json: JSON.stringify({ message: "saved data" }) });
    // 会话临时资产在启动时回收；恢复前快照仍保留它的原始字节。
    expect(await readFile(join(report.snapshotPath!, "before/assets", assetId))).toEqual(asset);
  } finally {
    after.close();
  }
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  const grant = await invoke<PluginInstallDraft>(page, "plugins_prepare", {
    path: join(native.root, "backup-package"),
  });
  await invoke(page, "plugins_install", { token: grant.token, permissions: ["secrets:read"] });
  await invoke(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "backup" },
  });
  await expect
    .poll(() =>
      native.browser
        .contexts()[0]!
        .pages()
        .some((view) => view.url().includes(`${pluginId}/dist/index.html`)),
    )
    .toBe(true);
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
  expect(
    await invoke(view, "plugin_bridge", {
      request: {
        requestId: "restored-key",
        method: "settings.getSecret",
        params: { field: "token" },
      },
    }),
  ).toMatchObject({ ok: true, result: "test-key-after" });
  await expect(
    invoke(view, "backups_export", { path: join(native.root, "forbidden.zip") }),
  ).rejects.toBeDefined();
});

test("备份重启恢复仍持有已封装录制资产，不恢复屏幕授权且不丢待保存结果", async ({ native }) => {
  let page = native.page;
  await plugin(page, native.root, ["screen:record"]);
  // 关闭嵌入页只会回到搜索，会话由保活时长回收；设为立即回收以便观察会话资产清理。
  const host = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...host.value,
        pluginPreferences: {
          ...host.value.pluginPreferences,
          [pluginId]: { ...DEFAULT_PLUGIN_PREFERENCES, sessionIdleMinutes: "immediate" },
        },
      },
      expectedRevision: host.revision,
    },
  });
  const assetId = `asset-${randomUUID()}`;
  const taskId = `record-task-${randomUUID()}`;
  const bytes = redGif();
  const saved: RecordingSnapshot = {
    taskId,
    state: "completed",
    elapsedMs: 100,
    byteSize: bytes.length,
    format: "gif",
    systemAudio: { enabled: false, volume: 1 },
    microphone: { enabled: false, volume: 1 },
    resultAssetId: assetId,
  };
  await mkdir(join(native.root, "assets"), { recursive: true });
  await writeFile(join(native.root, "assets", assetId), bytes);
  const database = new DatabaseSync(join(native.root, "sol.db"));
  try {
    database.exec("PRAGMA foreign_keys=ON");
    database
      .prepare("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?,?)")
      .run(
        assetId,
        pluginId,
        assetId,
        "image/gif",
        bytes.length,
        createHash("sha256").update(bytes).digest("hex"),
        Date.now(),
        32,
        24,
      );
    database
      .prepare("INSERT INTO recording_task VALUES(?,?,?,?,?,?,?)")
      .run(taskId, pluginId, "completed", 0, assetId, JSON.stringify(saved), Date.now());
  } finally {
    database.close();
  }
  page = await native.restart();
  const open = async () => {
    const started = await invoke<{ invocationId: string; sessionId: string }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:inspect`, query: "record backup" },
    });
    await expect
      .poll(() =>
        native.browser
          .contexts()[0]!
          .pages()
          .some((view) => view.url().includes(`${pluginId}/dist/index.html`)),
      )
      .toBe(true);
    const view = native.browser
      .contexts()[0]!
      .pages()
      .find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
    await expect(view.locator("pre")).toContainText(started.invocationId);
    return { view, sessionId: started.sessionId };
  };
  let { view, sessionId } = await open();
  expect(
    await invoke(view, "plugin_bridge", {
      request: {
        requestId: "backup-record-current",
        method: "screen.record.getCurrent",
        params: {},
      },
    }),
  ).toMatchObject({ ok: true, result: saved });
  const resource = await invoke<{ ok: boolean; result: { url: string; token: string } }>(
    view,
    "plugin_bridge",
    { request: { requestId: "backup-record-url", method: "assets.getUrl", params: { assetId } } },
  );
  expect(resource.ok).toBe(true);
  expect(
    await view.evaluate(async (url) => {
      const image = new Image();
      image.src = url;
      await image.decode();
      return [image.naturalWidth, image.naturalHeight];
    }, resource.result.url),
  ).toEqual([32, 24]);
  await invoke(view, "plugin_bridge", {
    request: {
      requestId: "backup-record-release-url",
      method: "assets.releaseUrl",
      params: { token: resource.result.token },
    },
  });
  const path = join(native.root, "record-backup.zip");
  await invoke(page, "backups_export", { path });
  expect(archive(path)[`assets/${assetId}`]).toEqual(bytes);
  expect(
    await invoke(view, "plugin_bridge", {
      request: {
        requestId: "backup-record-cancel",
        method: "screen.record.cancel",
        params: { taskId },
      },
    }),
  ).toMatchObject({ ok: true });
  await invoke(page, "plugin_control", { sessionId, action: "close" });
  // 取消录制后任务行已删除，会话回收时资产不再被外键持有，本地临时文件应被清理。
  await expect
    .poll(() =>
      access(join(native.root, "assets", assetId)).then(
        () => true,
        () => false,
      ),
    )
    .toBe(false);
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  expect(preview).toMatchObject({
    plugins: (await invoke<PluginSummary[]>(page, "plugins_list")).length,
    assets: 1,
  });
  await invoke(page, "backups_schedule", { token: preview.token });
  page = await native.restart();
  expect(await invoke<BackupStatus>(page, "backups_status", { cancel: false })).toMatchObject({
    outcome: "restored",
  });
  expect(await readFile(join(native.root, "assets", assetId))).toEqual(bytes);
  const restored = new DatabaseSync(join(native.root, "sol.db"), { readOnly: true });
  try {
    const row = restored
      .prepare("SELECT snapshot_json, asset_id, saved FROM recording_task WHERE id=?")
      .get(taskId)!;
    expect(JSON.parse(row.snapshot_json as string)).toEqual(saved);
    expect(row.asset_id).toBe(assetId);
    expect(row.saved).toBe(0);
  } finally {
    restored.close();
  }
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId)!
      .permissions,
  ).toEqual([]);
  ({ view, sessionId } = await open());
  expect(
    await invoke(view, "plugin_bridge", {
      request: {
        requestId: "backup-record-no-grant",
        method: "screen.record.getCurrent",
        params: {},
      },
    }),
  ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  await expect(invoke(page, "plugins_enable", { pluginId, enabled: false })).rejects.toMatchObject({
    code: "CONFLICT",
  });
});

test("预览、排队后篡改被拒绝；取消恢复与目标覆盖保护保持原数据", async ({ page, native }) => {
  const path = join(native.root, "backup.zip");
  await invoke(page, "backups_export", { path });
  const bytes = await readFile(path);
  await expect(invoke(page, "backups_export", { path })).rejects.toMatchObject({
    code: "CONFLICT",
  });
  expect(await readFile(path)).toEqual(bytes);
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  await invoke(page, "backups_schedule", { token: preview.token });
  await invoke(page, "backups_status", { cancel: true });
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: true })).queued).toBe(false);
  const second = await invoke<BackupPreview>(page, "backups_prepare", { path });
  await invoke(page, "backups_schedule", { token: second.token });
  await writeFile(join(native.root, ".restore/incoming/settings.json"), "{}");
  const original = await nativeSettings(page);
  page = await native.restart();
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).outcome).toBe(
    "failed",
  );
  expect((await nativeSettings(page)).value).toEqual(original.value);
});

test("真实进程重启回滚半途切换；文件占用时保持原设置", async ({ page, native }) => {
  const path = join(native.root, "backup.zip");
  const original = await nativeSettings(page);
  await invoke(page, "backups_export", { path });
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  await invoke(page, "backups_schedule", { token: preview.token });
  await native.terminate();
  const stage = join(native.root, ".restore");
  await mkdir(join(stage, "before"));
  await cp(join(stage, "incoming"), join(stage, "next"), { recursive: true });
  const present: string[] = [];
  for (const name of [
    "settings.json",
    "sol.db-wal",
    "sol.db-shm",
    "sol.db",
    "plugin-settings",
    "config",
    "assets",
  ]) {
    if (
      await stat(join(native.root, name)).then(
        () => true,
        () => false,
      )
    )
      present.push(name);
  }
  await writeFile(join(stage, "journal.json"), JSON.stringify({ phase: "switching", present }));
  await rename(join(native.root, "settings.json"), join(stage, "before/settings.json"));
  await rename(join(stage, "next/settings.json"), join(native.root, "settings.json"));
  page = await native.restart();
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).outcome).toBe(
    "rolledBack",
  );
  expect((await nativeSettings(page)).value).toEqual(original.value);
  const second = await invoke<BackupPreview>(page, "backups_prepare", { path });
  await invoke(page, "backups_schedule", { token: second.token });
  await native.terminate();
  const release = await lockConfiguration(native.root, join(native.root, "settings.json"));
  try {
    page = await native.restart();
    expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).outcome).toBe(
      "rolledBack",
    );
    expect((await nativeSettings(page)).value).toEqual(original.value);
  } finally {
    await release();
  }
});

test("设置界面通过真实保存和打开对话框导出、预览、排队与取消", async ({ page, native }) => {
  await openSettings(page);
  const panel = page.getByTestId("backup-settings");
  const path = join(native.root, "ui-backup.zip");
  const installedCount = (await invoke<PluginSummary[]>(page, "plugins_list")).length;
  await panel.getByRole("button", { name: "导出备份", exact: true }).click();
  await selectBackup(native.pid, path);
  // 页面同时可能显示恢复状态与导出提示，按文案收窄到导出结果。
  await expect(panel.getByRole("status").filter({ hasText: "备份已保存" })).toBeVisible();
  await panel.getByRole("button", { name: "选择恢复备份", exact: true }).click();
  await selectBackup(native.pid, path);
  await expect(panel.getByText(`${installedCount} 个插件`, { exact: false })).toBeVisible();
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).queued).toBe(
    false,
  );
  await panel.getByRole("button", { name: "下次启动恢复", exact: true }).click();
  await expect(panel.getByRole("button", { name: "取消待恢复任务" })).toBeVisible();
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).queued).toBe(true);
  await panel.getByRole("button", { name: "取消待恢复任务" }).click();
  await expect(panel.getByRole("button", { name: "取消待恢复任务" })).toHaveCount(0);
  expect((await invoke<BackupStatus>(page, "backups_status", { cancel: false })).queued).toBe(
    false,
  );
});

test("旧备份恢复宿主设置并报告跳过的旧插件", async ({ page: initial, native }) => {
  let page = initial;
  const installed = await plugin(page, native.root);
  await invoke(page, "plugins_settings_save", {
    pluginId,
    values: { prefix: "备份内配置" },
    expectedRevision: installed.settings.revision,
  });
  const host = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...host.value, placeholder: "备份内宿主设置" },
      expectedRevision: host.revision,
    },
  });
  await native.terminate();
  // 把安装行改写成硬切前的清单：隐藏字段会让备份校验只跳过该插件。
  const database = new DatabaseSync(join(native.root, "sol.db"));
  try {
    const row = database
      .prepare("SELECT manifest_json FROM installed_plugin WHERE id=?")
      .get(pluginId) as { manifest_json: string };
    const manifest = JSON.parse(row.manifest_json) as Record<string, unknown>;
    delete manifest.engines;
    Object.assign(manifest, {
      schemaVersion: 1,
      apiVersion: 1,
      settingsVersion: 1,
      minHostVersion: "0.0.0",
    });
    database
      .prepare("UPDATE installed_plugin SET manifest_json=? WHERE id=?")
      .run(JSON.stringify(manifest), pluginId);
  } finally {
    database.close();
  }
  page = await native.restart();
  const path = join(native.root, "legacy-backup.zip");
  await invoke(page, "backups_export", { path });
  const changed = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...changed.value, placeholder: "备份后被本机修改" },
      expectedRevision: changed.revision,
    },
  });
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  // 只有测试插件的旧清单被跳过；自动安装的官方插件仍然有效并计入预览。
  expect(preview.plugins).toBe((await invoke<PluginSummary[]>(page, "plugins_list")).length - 1);
  expect(preview.skippedPlugins).toEqual([pluginId]);
  await invoke(page, "backups_schedule", { token: preview.token });
  page = await native.restart();
  const status = await invoke<BackupStatus>(page, "backups_status", { cancel: false });
  expect(status).toMatchObject({ outcome: "restored", skippedPlugins: [pluginId] });
  expect((await nativeSettings(page)).value.placeholder).toBe("备份内宿主设置");
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).some((plugin) => plugin.id === pluginId),
  ).toBe(false);
  expect(
    await readFile(join(native.root, "plugin-settings", `${pluginId}.json`), "utf8").catch(
      () => null,
    ),
  ).toBeNull();
});
