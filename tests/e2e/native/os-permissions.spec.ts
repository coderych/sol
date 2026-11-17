import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { CapabilityStatus, PluginInstallDraft } from "@sol/core";
import { expect, invoke, test } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-toolbox";
type Reply = { ok: boolean; result?: CapabilityStatus; error?: { code: string } };
let sequence = 0;
function request(view: Page, invocationId: string | undefined, feature: string, extra = {}) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: {
      requestId: `permission-${++sequence}`,
      invocationId,
      method: "host.requestOsPermission",
      params: { feature, ...extra },
    },
  });
}

test("系统权限申请返回单项状态，拒绝未授权和旧调用，QuickJS 共用授权校验", async ({
  page,
  native,
}) => {
  const path = join(native.root, "permission-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "assets"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.permissions = ["network:interfaces", "screen:record"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function () {
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type, payload}) => {
      if (type !== "invoke") return;
      const invocationId = payload.context.invocationId;
      const granted = bridge.invoke({requestId:"granted",invocationId,method:"host.requestOsPermission",params:{feature:"network:interfaces"}});
      const denied = bridge.invoke({requestId:"denied",invocationId,method:"host.requestOsPermission",params:{feature:"clipboard:paste"}});
      bridge.send({type:"complete",invocationId,result:{data:{granted,denied}}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{apiVersion:1,handlers:["copyInput"]}});
  })();`,
  );
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: ["network:interfaces"],
  });
  const started = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "permissions" },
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
  const status = await request(view, started.invocationId, "network:interfaces");
  expect(status).toMatchObject({
    ok: true,
    result: {
      feature: "network:interfaces",
      supported: true,
      authorized: true,
      osPermission: "not-required",
    },
  });
  expect(await request(view, started.invocationId, "record:microphone")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  expect(
    await request(view, started.invocationId, "network:interfaces", { pluginId: "forged" }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  for (const invocationId of [undefined, "stale"]) {
    expect(await request(view, invocationId, "network:interfaces")).toMatchObject({
      ok: false,
      error: { code: "INVALID_CONTEXT" },
    });
  }
  const script = await invoke<{ data: { granted: Reply; denied: Reply } }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input`, query: "" },
  });
  expect(script.data.granted).toMatchObject({ ok: true, result: status.result });
  expect(script.data.denied).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
});
