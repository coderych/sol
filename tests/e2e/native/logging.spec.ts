import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft } from "@sol/core";
import { expect, invoke, test } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-toolbox";
type Reply = { ok: boolean; error?: { code: string } };
let sequence = 0;
function call(view: Page, invocationId: string, params: object) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId: `log-${++sequence}`, invocationId, method: "log.write", params },
  });
}
async function install(page: Page, path = fixture) {
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
}
async function logs(root: string) {
  const folder = join(root, "logs");
  const files = await readdir(folder);
  return (
    await Promise.all(
      files
        .filter((file) => file.endsWith(".log"))
        .map((file) => readFile(join(folder, file), "utf8")),
    )
  ).join("\n");
}

test("真实插件日志保留等级与来源，脱敏正文和字段，跨调用限速不影响完成", async ({
  page,
  native,
}) => {
  await install(page);
  const started = await invoke<{ sessionId: string; invocationId: string }>(page, "plugins_run", {
    request: {
      commandId: `${pluginId}:inspect`,
      query: "log-private-query",
      input: { kind: "text", text: "log-private-clipboard" },
    },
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
  expect(
    await call(view, started.invocationId, {
      level: "info",
      message: "log-native-info\nsecond line",
      fields: {
        count: 2,
        nested: [{ apiKey: "log-private-key", clipboardText: "log-private-clipboard" }],
        location: "C:\\Users\\owner log-private-user\\file.txt",
        known: "log-private-query",
      },
    }),
  ).toMatchObject({ ok: true });
  for (const level of ["warn", "error", "debug"]) {
    expect(
      await call(view, started.invocationId, {
        level,
        message: `log-native-${level}`,
      }),
    ).toMatchObject({ ok: true });
  }
  expect(
    await call(view, started.invocationId, {
      level: "info",
      message: 'password="left,log-private-right"; status=ok',
    }),
  ).toMatchObject({ ok: true });
  expect(
    await call(view, started.invocationId, {
      level: "trace",
      message: "log-native-invalid",
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  for (let index = 0; index < 56; index++) {
    expect(
      await call(view, started.invocationId, {
        level: "info",
        message: `log-native-batch-${index}`,
      }),
    ).toMatchObject({ ok: true });
  }
  const renewed = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "renewed" },
  });
  await expect(view.locator("pre")).toContainText(renewed.invocationId);
  expect(
    await call(view, started.invocationId, {
      level: "info",
      message: "log-native-stale",
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  expect(
    await call(view, renewed.invocationId, {
      level: "info",
      message: "log-native-overflow",
    }),
  ).toMatchObject({ ok: true });
  await expect.poll(() => logs(native.root)).toContain("已丢弃 1 条");
  const output = await logs(native.root);
  expect(output).toContain('"pluginId":"com.sol.test-toolbox"');
  expect(output).toContain(`"sessionId":"${started.sessionId}"`);
  expect(output).toContain("log-native-info\\nsecond line");
  expect(output).toMatch(/INFO[^\r\n]+log-native-info/);
  expect(output).toMatch(/WARN[^\r\n]+log-native-warn/);
  expect(output).toMatch(/ERROR[^\r\n]+log-native-error/);
  expect(output).toContain('"count":2');
  expect(output).toContain("[REDACTED]");
  expect(output).not.toMatch(/log-private-|log-native-(debug|invalid|stale|overflow)/);
  expect(
    await invoke<Reply>(view, "plugin_bridge", {
      request: {
        requestId: `complete-${++sequence}`,
        invocationId: renewed.invocationId,
        method: "commands.complete",
        params: { result: { data: "done" } },
      },
    }),
  ).toMatchObject({ ok: true });
});

test("真实 QuickJS 日志进入同一宿主日志文件，日志调用不代替业务结果", async ({ page, native }) => {
  const path = join(native.root, "log-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await writeFile(
    join(path, "dist/actions.js"),
    `(function () {
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type, payload}) => {
      if (type !== "invoke") return;
      const invocationId = payload.context.invocationId;
      const logged = bridge.invoke({requestId:"log",invocationId,method:"log.write",params:{
        level:"info",message:"script-log-native",fields:{secret:"script-private-key",count:1}
      }});
      bridge.send({type:"complete",invocationId,result:{data:{logged}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
  );
  await install(page, path);
  const result = await invoke<{ data: { logged: Reply } }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input`, query: "" },
  });
  expect(result.data.logged).toMatchObject({ ok: true });
  await expect.poll(() => logs(native.root)).toContain("script-log-native");
  const output = await logs(native.root);
  expect(output).toContain('"pluginId":"com.sol.test-toolbox"');
  expect(output).toContain('"secret":"[REDACTED]"');
  expect(output).not.toContain("script-private-key");
});
