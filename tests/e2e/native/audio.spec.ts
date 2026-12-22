import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { AudioDevice, CapabilityStatus } from "@sol/core";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const pluginId = "com.sol.test-audio";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string } };
let sequence = 0;
const call = <T>(view: Page, method: string, params: object = {}) =>
  invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `audio-${++sequence}`, method, params },
  });
async function install(page: Page, native: NativeSession, grants = ["screen:record"]) {
  const path = join(native.root, "audio-package");
  await mkdir(path);
  for (const name of ["sol.plugin.json", "dist", "public"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = ["screen:record"];
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge = globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(event => {
      if(event.type !== "invoke") return;
      const reply = bridge.invoke({requestId:"devices",method:"screen.record.devices",params:{}});
      bridge.send({type:"complete",invocationId:event.payload.context.invocationId,result:{data:reply}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{handlers:["copyInput"]}});
  })();`,
  );
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: grants });
}
async function open(page: Page, native: NativeSession) {
  await invoke(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "audio devices" },
  });
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((view) => view.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText("audio devices");
  return view;
}

test("录制音源返回原生活动端点，系统音和麦克风分开，QuickJS 共用查询", async ({ page, native }) => {
  await install(page, native);
  const view = await open(page, native);
  const first = await call<AudioDevice[]>(view, "screen.record.devices");
  expect(first).toMatchObject({ ok: true });
  expect(Array.isArray(first.result)).toBe(true);
  const ids = new Set<string>();
  for (const device of first.result!) {
    expect(device.id).toMatch(/^\{0\.0\.[01]\.[0-9a-f]{8}\}\.\{[0-9a-f-]{36}\}$/i);
    expect(device.name.trim()).not.toBe("");
    expect(["system", "microphone"]).toContain(device.kind);
    expect(ids.has(device.id)).toBe(false);
    ids.add(device.id);
  }
  expect(await call(view, "screen.record.devices")).toMatchObject({
    ok: true,
    result: first.result,
  });
  const script = await invoke<{ data: Reply<AudioDevice[]> }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input` },
  });
  expect(script.data).toMatchObject({ ok: true, result: first.result });
  expect(
    await call<CapabilityStatus[]>(view, "host.getCapabilities", { features: ["screen:record"] }),
  ).toMatchObject({
    ok: true,
    result: [{ supported: true, authorized: true, osPermission: "not-required" }],
  });
});

test("媒体能力逐项采集和解码探测，支持与授权分开且不创建任务或资产", async ({ page, native }) => {
  await install(page, native, []);
  const view = await open(page, native);
  const assets = await readdir(join(native.root, "assets")).catch(() => []);
  const features = [
    "screen:capture",
    "screen:scroll-auto",
    "screen:scroll-manual",
    "screen:record",
    "record:mp4",
    "record:gif",
    "record:system-audio",
    "record:microphone",
    "record:pause",
  ];
  const reply = await call<CapabilityStatus[]>(view, "host.getCapabilities", { features });
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  expect(reply.result?.map((status) => status.feature)).toEqual(features);
  for (const status of reply.result!) {
    expect(status, status.feature).toMatchObject({ authorized: false });
    if (
      ["record:system-audio", "record:microphone"].includes(status.feature) &&
      !status.supported
    ) {
      expect(status.reason, status.feature).toEqual(expect.any(String));
      expect(status.osPermission).toMatch(/^(denied|not-required)$/);
      continue;
    }
    expect(status.supported, status.feature).toBe(true);
    expect(status.osPermission).toBe(
      status.feature === "record:microphone" ? "granted" : "not-required",
    );
    expect(status.reason).toBeUndefined();
  }
  expect(await readdir(join(native.root, "assets")).catch(() => [])).toEqual(assets);
  expect(await call(view, "screen.record.getCurrent")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
});

test("音源列表拒绝未授权和额外字段，端点元数据不等于录制支持", async ({ page, native }) => {
  await install(page, native, []);
  const view = await open(page, native);
  expect(await call(view, "screen.record.devices")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  const script = await invoke<{ data: Reply<AudioDevice[]> }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:copy-input` },
  });
  expect(script.data).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", {
    path: join(native.root, "audio-package"),
  });
  await invoke(page, "plugins_install", { token: draft.token, permissions: ["screen:record"] });
  const authorized = await open(page, native);
  expect(await call(authorized, "screen.record.devices", { deviceId: "fake" })).toMatchObject({
    ok: false,
    error: { code: "INVALID_ARGUMENT" },
  });
});
