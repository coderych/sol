import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { SETTINGS_VERSION, type HostSettingsSnapshot, type UsageRecord } from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";
import { openSettings } from "../support/ui";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const pluginId = "com.sol.test-toolbox";

async function install(page: Page, root: string) {
  const path = join(root, "idle-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"]) {
    await cp(join(fixture, name), join(path, name), { recursive: true });
  }
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.commands = [
    { ...manifest.commands[1], code: "idle", name: "空闲嵌入页面" },
    ...["busy", "hold", "visible", "minimized"].map((code) => ({
      ...manifest.commands[1],
      code,
      name: code,
      presentation: "detached",
      detachable: undefined,
      ...(code === "hold" && {
        argsSchema: { type: "object" },
        resultSchema: { type: "object" },
      }),
    })),
  ];
  manifest.permissions = ["commands:call"];
  manifest.scopes = { commands: [`${pluginId}:hold`] };
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/index.html"),
    '<!doctype html><pre></pre><script type="module" src="./idle.mjs"></script>',
  );
  await writeFile(
    join(path, "dist/idle.mjs"),
    `
    import { sol } from './sdk.mjs';
    let sessionId;
    sol.lifecycle.onEnter(context => {
      sessionId = context.sessionId;
      const output = document.querySelector('pre');
      output.dataset.command = context.commandCode;
      output.textContent = context.invocationId;
    });
    sol.lifecycle.onLeave(reason => localStorage.setItem('leave:' + sessionId, reason));
    sol.lifecycle.onDispose(() => {
      const key = 'disposed:' + sessionId;
      localStorage.setItem(key, String(Number(localStorage.getItem(key)) + 1));
    });
    sol.commands.ready();
  `,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: manifest.permissions });
}

async function limit(page: Page, minutes: number) {
  const current = await nativeSettings(page);
  return invoke<HostSettingsSnapshot>(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        pluginSessionIdleMinutes: minutes,
        returnToSearch: "never",
      },
      expectedRevision: current.revision,
    },
  });
}

async function open(page: Page, native: NativeSession, code: string) {
  const previous = new Set(native.browser.contexts()[0]!.pages());
  const session = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:${code}`, query: code },
  });
  const contents = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((tab) => tab.url().includes(`${pluginId}/dist/index.html`) && !previous.has(tab));
  await expect.poll(() => contents().length).toBe(1);
  const content = contents()[0]!;
  await expect(content.locator("pre")).toHaveText(session.invocationId);
  return { ...session, content };
}

async function disposals(observer: Page, sessionId: string) {
  return observer.evaluate((id) => Number(localStorage.getItem("disposed:" + id)), sessionId);
}

async function complete(
  session: Pick<Awaited<ReturnType<typeof open>>, "content" | "invocationId">,
) {
  expect(
    await invoke(session.content, "plugin_bridge", {
      request: {
        requestId: "complete",
        invocationId: session.invocationId,
        method: "commands.complete",
        params: { result: { data: {} } },
      },
    }),
  ).toMatchObject({ ok: true });
}

async function hide(session: Awaited<ReturnType<typeof open>>) {
  expect(
    await invoke(session.content, "plugin_bridge", {
      request: { requestId: "hide", method: "window.hide", params: {} },
    }),
  ).toMatchObject({ ok: true });
}

test("真实空闲回收不受轮询保活，调低即时生效，保护可见页面和活动调用", async ({ page, native }) => {
  test.setTimeout(180_000);
  await limit(page, 0);
  await install(page, native.root);
  const idle = await open(page, native, "idle");
  await complete(idle);
  await hide(idle);
  const busy = await open(page, native, "busy");
  const heldCall = invoke(busy.content, "plugin_bridge", {
    request: {
      requestId: "hold",
      invocationId: busy.invocationId,
      method: "commands.call",
      params: { commandId: `${pluginId}:hold`, call: { args: {} } },
      timeoutMs: 120_000,
    },
  }).catch((error: unknown) => ({ error }));
  let held: Page | undefined;
  await expect
    .poll(async () => {
      for (const content of native.browser.contexts()[0]!.pages()) {
        if (await content.locator('pre[data-command="hold"]').count()) {
          held = content;
          return true;
        }
      }
      return false;
    })
    .toBe(true);
  await hide(busy);
  const visible = await open(page, native, "visible");
  await complete(visible);
  const minimized = await open(page, native, "minimized");
  await complete(minimized);
  const shell = native.browser
    .contexts()[0]!
    .pages()
    .find((tab) => tab.url().includes(`sessionId=${minimized.sessionId}`))!;
  await invoke(shell, "plugin:window|minimize", { label: `plugin-window-${minimized.sessionId}` });
  await invoke(page, "plugins_settings_open", { pluginId });
  const settings = native.browser
    .contexts()[0]!
    .pages()
    .find((tab) => tab.url().endsWith("/dist/settings.html"))!;
  await invoke(settings, "plugin_bridge", {
    request: { requestId: "hide", method: "window.hide", params: {} },
  });
  // 按真实分钟等待；持续读取配置不能延长不可见页面的宿主计时。
  await idle.content.evaluate(() => {
    const bridge = (
      globalThis as unknown as {
        __SOL_TRANSPORT__: { invoke: (request: object) => Promise<unknown> };
      }
    ).__SOL_TRANSPORT__;
    setInterval(
      () =>
        void bridge.invoke({ requestId: crypto.randomUUID(), method: "settings.get", params: {} }),
      300,
    );
  });
  const deadline = Date.now() + 66_000;
  while (Date.now() < deadline) {
    await page.waitForTimeout(5000);
    const current = await nativeSettings(page);
    const reason = await visible.content.evaluate(
      (id) => localStorage.getItem("leave:" + id),
      idle.sessionId,
    );
    expect(
      idle.content.isClosed(),
      JSON.stringify({
        idle: current.value.pluginSessionIdleMinutes,
        preferences: current.value.pluginPreferences,
        returnTimer: current.value.returnToSearch,
        reason,
      }),
    ).toBe(false);
  }
  expect(minimized.content.isClosed()).toBe(false);
  await limit(page, 2);
  expect(idle.content.isClosed()).toBe(false);
  await limit(page, 1);
  await expect.poll(() => idle.content.isClosed()).toBe(true);
  expect(minimized.content.isClosed()).toBe(false);
  expect(await disposals(visible.content, idle.sessionId)).toBe(1);
  expect(await disposals(visible.content, minimized.sessionId)).toBe(0);
  expect(busy.content.isClosed()).toBe(false);
  expect(visible.content.isClosed()).toBe(false);
  expect(settings.isClosed()).toBe(false);
  await expect(invoke(page, "plugin_session", { sessionId: idle.sessionId })).rejects.toMatchObject(
    { code: "INVALID_CONTEXT" },
  );
  const records = await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 });
  expect(records.filter((record) => record.kind === "command")).toHaveLength(4);
  const reopened = await open(page, native, "idle");
  expect(reopened.sessionId).not.toBe(idle.sessionId);
  await complete(reopened);
  // 活动调用结束后从此刻计时，先前隐藏时间不能直接用于回收。
  await complete({
    content: held!,
    invocationId: (await held!.locator('pre[data-command="hold"]').textContent())!,
  });
  expect(await heldCall).toMatchObject({ ok: true });
  await expect
    .poll(() => busy.content.isClosed(), { timeout: 65_000, intervals: [1000] })
    .toBe(true);
  expect(await disposals(visible.content, busy.sessionId)).toBe(1);
  expect(reopened.content.isClosed()).toBe(false);
  expect(visible.content.isClosed()).toBe(false);
  expect(settings.isClosed()).toBe(false);
});

test("全局回收分钟设置校验、保存和重启保留", async ({ page, native }) => {
  expect((await nativeSettings(page)).value.pluginSessionIdleMinutes).toBe(10);
  const current = await nativeSettings(page);
  for (const invalid of [-1, 1441, 0.5, "1"]) {
    await expect(
      invoke(page, "settings_save", {
        request: {
          value: { ...current.value, pluginSessionIdleMinutes: invalid },
          expectedRevision: current.revision,
        },
      }),
    ).rejects.toMatchObject({ code: "settings_invalid" });
  }
  await limit(page, 1440);
  await openSettings(page);
  const control = page.getByRole("spinbutton", { name: "空闲插件回收（分钟）" });
  await expect(control).toHaveValue("1440");
  await control.fill("15");
  await control.press("Tab");
  await expect
    .poll(async () => (await nativeSettings(page)).value.pluginSessionIdleMinutes)
    .toBe(15);
  const host = await native.restart();
  expect((await nativeSettings(host)).value.pluginSessionIdleMinutes).toBe(15);
});

test("恢复待确认日志保持原 revision，下一次保存递增版本", async ({ page, native }) => {
  const before = await nativeSettings(page);
  const values: Record<string, unknown> = { ...before.value, placeholder: "旧日志恢复" };
  const document = { schemaVersion: SETTINGS_VERSION, revision: before.revision + 1, values };
  await native.terminate();
  const db = new DatabaseSync(join(native.root, "sol.db"));
  db.prepare("INSERT INTO config_write_journal(item_key,config_json) VALUES('settings',?)").run(
    JSON.stringify(document),
  );
  db.close();
  const host = await native.restart();
  expect(await nativeSettings(host)).toMatchObject({
    revision: document.revision,
    value: { pluginSessionIdleMinutes: 10, placeholder: "旧日志恢复" },
    diagnostics: [],
  });
  const connection = new DatabaseSync(join(native.root, "sol.db"));
  expect(
    connection.prepare("SELECT COUNT(*) AS count FROM config_write_journal").get()?.count,
  ).toBe(0);
  connection.close();
  await limit(host, 20);
  expect(JSON.parse(await readFile(join(native.root, "settings.json"), "utf8"))).toMatchObject({
    schemaVersion: SETTINGS_VERSION,
    revision: document.revision + 1,
    values: { pluginSessionIdleMinutes: 20, placeholder: "旧日志恢复" },
  });
});
