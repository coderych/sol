import { join } from "node:path";
import { readFile } from "node:fs/promises";
import { DatabaseSync } from "node:sqlite";
import { OFFICIAL_SOURCE_ID, SETTINGS_VERSION, type PluginMarketSource } from "@sol/core";
import { test, expect, invoke, nativeSettings } from "../support/native-host";

test("市场来源保存完整身份与禁用状态，16 项上限拒绝整个保存且重启保留", async ({
  page,
  native,
}) => {
  const before = await nativeSettings(page);
  expect(before.value.pluginSources).toEqual([
    {
      id: OFFICIAL_SOURCE_ID,
      name: "官方插件",
      kind: "directory",
      url: "sol://official-market",
      enabled: true,
    },
  ]);
  const sources: PluginMarketSource[] = [
    {
      id: "public",
      name: "公共索引",
      kind: "index",
      url: "https://example.com/index.json",
      enabled: true,
    },
    { id: "local", name: "本地目录", kind: "directory", url: native.root, enabled: false },
    {
      id: "git",
      name: "Git 标签",
      kind: "git",
      url: "https://example.com/market.git",
      reference: "release/v1",
      enabled: true,
    },
  ];
  await invoke(page, "settings_save", {
    request: {
      value: { ...before.value, pluginSources: sources },
      expectedRevision: before.revision,
    },
  });
  const saved = await nativeSettings(page);
  const tooMany = Array.from({ length: 17 }, (_, index) => ({
    ...sources[0]!,
    id: `source-${index}`,
    url: `https://example.com/${index}`,
  }));
  await expect(
    invoke(page, "settings_save", {
      request: {
        value: { ...saved.value, pluginSources: tooMany },
        expectedRevision: saved.revision,
      },
    }),
  ).rejects.toMatchObject({ code: "settings_invalid" });
  expect(await nativeSettings(page)).toMatchObject({
    revision: saved.revision,
    value: { pluginSources: sources },
  });
  const host = await native.restart();
  expect(await nativeSettings(host)).toMatchObject({
    revision: saved.revision,
    value: { pluginSources: sources },
  });
  expect(JSON.parse(await readFile(join(native.root, "settings.json"), "utf8"))).toMatchObject({
    schemaVersion: SETTINGS_VERSION,
    values: { pluginSources: sources },
  });
});

test("非当前版本的设置日志不再迁移，保留原设置与版本", async ({ page, native }) => {
  const before = await nativeSettings(page);
  const revision = before.revision + 1;
  await native.terminate();
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.prepare(
      "INSERT INTO config_write_journal(item_key,config_json,sync_effect_json) VALUES('settings',?,'null')",
    ).run(
      JSON.stringify({
        schemaVersion: 7,
        revision,
        values: { ...before.value, placeholder: "v7 恢复" },
      }),
    );
  } finally {
    db.close();
  }
  const host = await native.restart();
  const restored = await nativeSettings(host);
  expect(restored.revision).toBe(before.revision);
  expect(restored.value.placeholder).toBe(before.value.placeholder);
  expect(JSON.parse(await readFile(join(native.root, "settings.json"), "utf8"))).toMatchObject({
    schemaVersion: SETTINGS_VERSION,
    revision: before.revision,
    values: { placeholder: before.value.placeholder },
  });
});
