import { execFile } from "node:child_process";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type { PluginInstallDraft } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const confirm = fileURLToPath(new URL("../../fixtures/confirm-dialog.ps1", import.meta.url));
const execute = promisify(execFile);
const pluginId = "com.sol.system-test";
type Reply = { ok: boolean; result?: unknown; error?: { code: string } };
let sequence = 0;
function call(view: Page, invocationId: string, method: string, params: object) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId: `system-${++sequence}`, invocationId, method, params },
  });
}
async function open(page: Page, native: NativeSession, permissions: string[], script = false) {
  const path = join(native.root, "system-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = [
    "notifications:show",
    "system:lock",
    "system:sleep",
    "system:empty-recycle-bin",
  ];
  if (script)
    await writeFile(
      join(path, "dist/actions.js"),
      `(function () {
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type, payload}) => {
      if (type !== "invoke") return;
      const invocationId = payload.context.invocationId;
      const notification = bridge.invoke({requestId:"notification",invocationId,method:"notification.show",params:{notification:{title:"denied",body:"denied"}}});
      const system = bridge.invoke({requestId:"system",invocationId,method:"system.run",params:{action:"lock"}});
      bridge.send({type:"complete",invocationId,result:{data:{notification,system}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
    );
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions });
  const started = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "system test" },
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
  await expect(view.locator("pre")).toContainText('"invocationId"');
  return { view, invocationId: started.invocationId };
}

test("真实通知提交与参数校验，系统动作独立授权并拒绝任意命令", async ({ page, native }) => {
  const { view, invocationId } = await open(page, native, ["notifications:show"]);
  expect(
    await call(view, invocationId, "notification.show", {
      notification: { title: "Sol 原生测试", body: "插件通知能力验证" },
    }),
  ).toMatchObject({ ok: true });
  expect(
    await call(view, invocationId, "notification.show", {
      notification: { title: " ", body: "invalid" },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  for (const action of ["lock", "sleep", "empty-recycle-bin"]) {
    expect(await call(view, invocationId, "system.run", { action })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
  }
  expect(await call(view, invocationId, "system.run", { action: "cmd /c anything" })).toMatchObject(
    { ok: false, error: { code: "INVALID_ARGUMENT" } },
  );
  const capabilities = await call(view, invocationId, "host.getCapabilities", {
    features: ["notifications:show", "system:lock", "system:sleep", "system:empty-recycle-bin"],
  });
  expect(capabilities.result).toEqual([
    expect.objectContaining({ feature: "notifications:show", supported: true, authorized: true }),
    expect.objectContaining({ feature: "system:lock", supported: true, authorized: false }),
    expect.objectContaining({ feature: "system:sleep", supported: true, authorized: false }),
    expect.objectContaining({
      feature: "system:empty-recycle-bin",
      supported: true,
      authorized: false,
    }),
  ]);
  expect(
    await call(view, "old", "notification.show", {
      notification: { title: "stale", body: "stale" },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
});

test("QuickJS 与 UI 使用同一通知和系统动作授权边界", async ({ page, native }) => {
  await open(page, native, [], true);
  const result = await invoke<{ data: { notification: Reply; system: Reply } }>(
    page,
    "plugins_run",
    { request: { commandId: `${pluginId}:copy-input` } },
  );
  expect(result.data.notification).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  expect(result.data.system).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
});

test("回收站由宿主确认；取消或替换调用不执行删除", async ({ page, native }) => {
  const { view, invocationId } = await open(page, native, ["system:empty-recycle-bin"]);
  const cancelled = call(view, invocationId, "system.run", { action: "empty-recycle-bin" });
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      confirm,
      "-ProcessId",
      String(native.pid),
      "-Title",
      "清空回收站",
      "-ButtonId",
      "2",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  expect(await cancelled).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
  const stale = call(view, invocationId, "system.run", { action: "empty-recycle-bin" });
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      confirm,
      "-ProcessId",
      String(native.pid),
      "-Title",
      "清空回收站",
      "-ButtonId",
      "0",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  await invoke(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "replace system call" },
  });
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      confirm,
      "-ProcessId",
      String(native.pid),
      "-Title",
      "清空回收站",
      "-ButtonId",
      "1",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  expect(await stale).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
  expect(
    await call(view, invocationId, "notification.show", {
      notification: { title: "denied", body: "denied" },
    }),
  ).toMatchObject({ ok: false });
});
