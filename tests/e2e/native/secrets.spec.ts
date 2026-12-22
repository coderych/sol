import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, readFile, realpath, rename, writeFile } from "node:fs/promises";
import { join, toNamespacedPath } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginSummary, SettingsSnapshot, JsonObject } from "@sol/core";
import {
  expect,
  invoke,
  lockConfiguration,
  test,
  type NativeSession,
} from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const cleanup = fileURLToPath(new URL("../../fixtures/test-credentials.ps1", import.meta.url));
const pluginId = "com.sol.test-credentials";
const field = "service.token";
const secret = "sol-native-test-key-仅用于测试";
type Reply = { ok: boolean; result?: unknown; error?: { code: string } };
let sequence = 0;

function call(view: Page, method: string, params: object = {}) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId: `secret-${++sequence}`, method, params },
  });
}
function hostSecret(page: Page, action: string, value?: string) {
  return invoke(page, "plugins_secret", { pluginId, field, action, value });
}
async function credentialCount(root: string, remove = false) {
  const canonical = toNamespacedPath(await realpath(root)).toLowerCase();
  const namespace = createHash("sha256").update(canonical).digest("hex");
  return Number(
    execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        cleanup,
        "-Prefix",
        `Sol/plugins/${namespace}/${pluginId}/`,
        ...(remove ? ["-Remove"] : []),
      ],
      { windowsHide: true, encoding: "utf8", timeout: 15_000 },
    ).trim(),
  );
}
test.afterEach(async ({ native }) => {
  await credentialCount(native.root, true);
});

async function prepare(native: NativeSession) {
  const path = join(native.root, "credential-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.name = "凭据测试插件";
  manifest.permissions = ["secrets:read"];
  manifest.settingsSchema.fields.push({
    key: "service",
    type: "object",
    fields: [{ key: "token", type: "password", label: "服务密钥", minLength: 4 }],
  });
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function () {
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type, payload}) => {
      if (type !== "invoke") return;
      const invocationId = payload.context.invocationId;
      const reply = bridge.invoke({requestId:"key", invocationId, method:"settings.getSecret", params:{field:"service.token"}});
      bridge.send({type:"complete", invocationId, result:{data:reply}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{handlers:["copyInput"]}});
  })();`,
  );
  return path;
}
async function install(page: Page, path: string, permissions: string[]) {
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions });
}
async function open(page: Page, native: NativeSession) {
  await invoke(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "secret test" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((page) => page.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText('"invocationId"');
  return view;
}
async function snapshot(page: Page) {
  return (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!.settings;
}
function document(root: string) {
  return readFile(join(root, "data/settings", `${pluginId}.json`), "utf8");
}

test("真实插件只可写声明凭据，未获读取授权时 UI 与 QuickJS 均拒绝", async ({ page, native }) => {
  const path = await prepare(native);
  await install(page, path, []);
  const view = await open(page, native);
  expect(await call(view, "settings.hasSecret", { field })).toMatchObject({
    ok: true,
    result: false,
  });
  expect(await call(view, "settings.setSecret", { field, value: secret })).toMatchObject({
    ok: true,
    result: null,
  });
  expect(await call(view, "settings.hasSecret", { field })).toMatchObject({
    ok: true,
    result: true,
  });
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  await expect(
    invoke(view, "plugins_secret", { pluginId, field, action: "has" }),
  ).rejects.toBeDefined();
  expect(
    await call(view, "settings.setSecret", { field: "undeclared", value: secret }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  const invalid = await call(view, "settings.setSecret", { field, value: "abc" });
  expect(invalid).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(JSON.stringify(invalid)).not.toContain("abc");
  expect(await call(view, "settings.setSecret", { field, value: "汉".repeat(854) })).toMatchObject({
    ok: false,
    error: { code: "QUOTA_EXCEEDED" },
  });
  const settings = await snapshot(page);
  expect(
    await call(view, "settings.set", {
      expectedRevision: settings.revision,
      values: { prefix: "", service: { token: secret } },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(await call(view, "settings.reset", { expectedRevision: settings.revision })).toMatchObject(
    { ok: true },
  );
  expect(await call(view, "settings.hasSecret", { field })).toMatchObject({
    ok: true,
    result: true,
  });
  const stored = await document(native.root);
  expect(stored).not.toContain(secret);
  expect(JSON.parse(stored)).toMatchObject({
    pluginId,
    secretRefs: { [field]: expect.any(String) },
    values: { prefix: "" },
  });
  expect(Object.keys(await snapshot(page)).sort()).toEqual(["revision", "values"]);
  expect(await credentialCount(native.root)).toBe(1);
  const script = await invoke<{ data: Reply }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input` },
  });
  expect(script.data).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
});

test("授权密钥重启与保留数据卸载后可用，清除数据卸载删除系统凭据", async ({ page, native }) => {
  test.setTimeout(90_000);
  const path = await prepare(native);
  await install(page, path, ["secrets:read"]);
  await hostSecret(page, "set", secret);
  let view = await open(page, native);
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: true,
    result: secret,
  });
  const script = await invoke<{ data: Reply }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input` },
  });
  expect(script.data).toMatchObject({ ok: true, result: secret });
  let host = await native.restart();
  view = await open(host, native);
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: true,
    result: secret,
  });
  await invoke(host, "plugins_uninstall", { pluginId, removeData: false });
  host = await native.restart();
  expect(await credentialCount(native.root)).toBe(1);
  await install(host, path, ["secrets:read"]);
  view = await open(host, native);
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: true,
    result: secret,
  });
  await invoke(host, "plugins_uninstall", { pluginId, removeData: true });
  expect(await credentialCount(native.root)).toBe(0);
  await expect(document(native.root)).rejects.toMatchObject({ code: "ENOENT" });
  await install(host, path, ["secrets:read"]);
  expect(await hostSecret(host, "has")).toBe(false);
});

test("兼容配置升级保留凭据，移除凭据字段的升级清理旧密钥", async ({ page, native }) => {
  const path = await prepare(native);
  await install(page, path, ["secrets:read"]);
  await hostSecret(page, "set", secret);
  const before = await document(native.root);
  const manifestPath = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.version = "0.2.0";
  manifest.settingsSchema.fields
    .find((field: { key: string }) => field.key === "service")
    .fields.push({ key: "timeout", type: "number", value: 10 });
  await writeFile(manifestPath, JSON.stringify(manifest));
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  expect(await document(native.root)).toBe(before);
  await invoke(page, "plugins_discard", { token: draft.token });
  expect(await document(native.root)).toBe(before);
  await install(page, path, ["secrets:read"]);
  const upgraded = JSON.parse(await document(native.root));
  expect(upgraded.secretRefs).toEqual(JSON.parse(before).secretRefs);
  expect(upgraded.revision).toBe(JSON.parse(before).revision + 1);
  expect(upgraded.values.service).toEqual({ timeout: 10 });
  const host = await native.restart();
  const view = await open(host, native);
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: true,
    result: secret,
  });
  manifest.version = "0.3.0";
  const service = manifest.settingsSchema.fields.find(
    (field: { key: string }) => field.key === "service",
  );
  service.fields = service.fields.filter((field: { key: string }) => field.key !== "token");
  await writeFile(manifestPath, JSON.stringify(manifest));
  const removedField = await invoke<{ token: string }>(host, "plugins_prepare", { path });
  expect(JSON.parse(await document(native.root))).toEqual(upgraded);
  await invoke(host, "plugins_install", {
    token: removedField.token,
    permissions: ["secrets:read"],
  });
  expect(JSON.parse(await document(native.root))).toMatchObject({
    values: upgraded.values,
    secretRefs: {},
  });
  expect(
    (await invoke<PluginSummary[]>(host, "plugins_list")).find((plugin) => plugin.id === pluginId)
      ?.version,
  ).toBe("0.3.0");
  expect(await call(await open(host, native), "settings.getSecret", { field })).toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
  expect(await credentialCount(native.root)).toBe(0);
});

test("配置文件占用时保留待提交凭据，重启恢复引用后只清理旧密钥", async ({ page, native }) => {
  const path = await prepare(native);
  await install(page, path, ["secrets:read"]);
  await hostSecret(page, "set", secret);
  const before = JSON.parse(await document(native.root));
  const release = await lockConfiguration(
    native.root,
    join(native.root, "data/settings", `${pluginId}.json`),
  );
  const replacement = "sol-journal-credential-恢复后可读";
  try {
    await expect(hostSecret(page, "set", replacement)).rejects.toMatchObject({ code: "IO_ERROR" });
    expect(JSON.parse(await document(native.root))).toEqual(before);
    expect(await credentialCount(native.root)).toBe(2);
  } finally {
    await release();
  }
  const host = await native.restart();
  const after = JSON.parse(await document(native.root));
  expect(after.revision).toBe(before.revision + 1);
  expect(after.secretRefs[field]).not.toBe(before.secretRefs[field]);
  expect(await credentialCount(native.root)).toBe(1);
  const view = await open(host, native);
  expect(await call(view, "settings.getSecret", { field })).toMatchObject({
    ok: true,
    result: replacement,
  });
  expect(await document(native.root)).not.toContain(replacement);
  expect(Object.keys(await snapshot(host)).sort()).toEqual(["revision", "values"]);
});

test("宿主密钥表单不回显旧值，普通草稿与凭据共享 revision 且事件不含凭据", async ({
  page,
  native,
}) => {
  const path = await prepare(native);
  await install(page, path, []);
  await invoke(page, "plugins_settings_open", { pluginId });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/settings.html`));
  const view = pages().find((page) => page.url().includes(`${pluginId}/dist/settings.html`))!;
  await view.evaluate(() => {
    const target = globalThis as typeof globalThis & {
      changes: unknown[];
      __SOL_TRANSPORT__: {
        subscribe(callback: (event: { type: string; payload: unknown }) => void): void;
      };
    };
    target.changes = [];
    target.__SOL_TRANSPORT__.subscribe(({ type, payload }) => {
      if (type === "settings") target.changes.push(payload);
    });
  });
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "凭据测试插件", exact: true })
    .click();
  await page
    .getByRole("article")
    .filter({ hasText: "凭据测试插件" })
    .getByRole("tab", { name: "设置", exact: true })
    .click();
  const input = page.getByLabel("服务密钥", { exact: true });
  await expect(input).toHaveAttribute("type", "password");
  await expect(page.getByRole("button", { name: "保存密钥", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "删除密钥", exact: true })).toHaveCount(0);
  await expect(page.locator("[data-plugin-settings]").getByRole("status")).toHaveCount(0);
  await input.fill(secret);
  await expect.poll(() => hostSecret(page, "has")).toBe(true);
  await expect(input).toHaveValue(secret);
  await expect
    .poll(() =>
      view.evaluate(
        () => (globalThis as typeof globalThis & { changes: unknown[] }).changes.length,
      ),
    )
    .toBe(1);
  const changes = await view.evaluate(
    () => (globalThis as typeof globalThis & { changes: SettingsSnapshot<JsonObject>[] }).changes,
  );
  expect(Object.keys(changes[0]!).sort()).toEqual(["revision", "values"]);
  expect(JSON.stringify(changes)).not.toContain(secret);
  await expect(page.getByRole("button", { name: "保存配置", exact: true })).toHaveCount(0);
  expect(await hostSecret(page, "has")).toBe(true);
  await expect(input).toHaveValue(secret);
  await page.getByRole("textbox", { name: "复制前缀", exact: true }).fill("自动保存普通配置");
  await expect.poll(async () => (await snapshot(page)).values.prefix).toBe("自动保存普通配置");
  expect((await snapshot(page)).revision).toBeGreaterThan(changes[0]!.revision);
  expect(await document(native.root)).not.toContain(secret);
  await input.fill("");
  await expect.poll(() => hostSecret(page, "has")).toBe(false);
  await expect.poll(() => credentialCount(native.root)).toBe(0);
});

test("手动配置经校验刷新动态指令，损坏内容保留且替换目录后继续监听", async ({ page, native }) => {
  const path = await prepare(native);
  const manifestPath = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.settingsSchema.fields.push({
    key: "entries",
    type: "list",
    item: { fields: [{ key: "name", type: "input" }] },
  });
  manifest.commandTemplates = [
    {
      code: "configured",
      type: "script",
      runtime: "dist/actions.js",
      handler: "copyInput",
      itemsSetting: "entries",
      matches: [{ type: "text" }],
    },
  ];
  await writeFile(manifestPath, JSON.stringify(manifest));
  await install(page, path, []);
  await hostSecret(page, "set", secret);
  const view = await open(page, native);
  const file = join(native.root, "data/settings", `${pluginId}.json`);
  const initial = JSON.parse(await document(native.root));
  const external = {
    ...initial,
    values: { prefix: "外部修改", entries: [{ id: "stable", name: "外部指令" }] },
  };
  await writeFile(file, JSON.stringify(external));
  await expect.poll(async () => (await snapshot(page)).values.prefix).toBe("外部修改");
  const accepted = await snapshot(page);
  expect(accepted.revision).toBe(initial.revision + 1);
  expect(await call(view, "settings.get")).toMatchObject({ ok: true, result: accepted });
  const summary = async () =>
    (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId)!;
  expect((await summary()).commands).toContainEqual(
    expect.objectContaining({ id: `${pluginId}:configured:stable`, name: "外部指令" }),
  );
  await writeFile(file, "{");
  await expect.poll(async () => (await summary()).settingsError).toBe("插件配置文件无效");
  expect(await snapshot(page)).toEqual(accepted);
  expect(await readFile(file, "utf8")).toBe("{");
  const invalid = { ...external, values: { prefix: 123, entries: [] } };
  await writeFile(file, JSON.stringify(invalid));
  await expect.poll(async () => (await summary()).settingsError).toContain("/prefix");
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "凭据测试插件", exact: true })
    .click();
  await page.getByRole("tab", { name: "设置", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("/prefix");
  expect(await readFile(file, "utf8")).toBe(JSON.stringify(invalid));
  const duplicate = {
    ...external,
    values: {
      prefix: "无效指令",
      entries: [
        { id: "same", name: "a" },
        { id: "same", name: "b" },
      ],
    },
  };
  await writeFile(file, JSON.stringify(duplicate));
  await expect.poll(async () => (await summary()).settingsError).toBe("列表项稳定 ID 不能重复");
  expect(await snapshot(page)).toEqual(accepted);
  await writeFile(file, JSON.stringify({ ...external, secretRefs: {} }));
  await expect
    .poll(async () => (await summary()).settingsError)
    .toContain("凭据引用只能由宿主管理");
  expect(await hostSecret(page, "has")).toBe(true);
  await rename(join(native.root, "data/settings"), join(native.root, "previous-settings"));
  await expect.poll(async () => (await summary()).settingsError).toBe("插件配置无法读取");
  await mkdir(join(native.root, "data/settings"));
  const repaired = { ...external, values: { prefix: "修复后", entries: [] } };
  await writeFile(file, JSON.stringify(repaired));
  await expect.poll(async () => (await snapshot(page)).values.prefix).toBe("修复后");
  await expect.poll(async () => (await summary()).settingsError).toBeNull();
  expect(
    (await summary()).commands.some((command) => command.id === `${pluginId}:configured:stable`),
  ).toBe(false);
  await expect(
    invoke(page, "plugins_settings_save", {
      pluginId,
      values: accepted.values,
      expectedRevision: accepted.revision,
    }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  const saved = await snapshot(page);
  // Wait through more than one debounce interval to detect self-write revision loops.
  await page.waitForTimeout(600);
  expect(await snapshot(page)).toEqual(saved);
  expect(await hostSecret(page, "has")).toBe(true);
});
