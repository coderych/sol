import { execFile, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, readFile, realpath, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join, toNamespacedPath } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type { NetworkInterface, PluginSummary } from "@sol/core";
import { expect, invoke, powershell, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const confirmDialog = fileURLToPath(new URL("../../fixtures/confirm-dialog.ps1", import.meta.url));
const cleanup = fileURLToPath(new URL("../../fixtures/test-credentials.ps1", import.meta.url));
const pluginId = "com.sol.test-credentials";
const field = "service.token";
const secret = "sol-http-native-test-key";
const execute = promisify(execFile);
type Reply = { ok: boolean; result?: unknown; error?: { code: string; message: string } };
let sequence = 0;

async function server() {
  const records: { path: string; closed: boolean }[] = [];
  let cross = "";
  const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  const stream = async (
    response: import("node:http").ServerResponse,
    events: { data: string; delay: number }[],
  ) => {
    if (response.destroyed || response.writableEnded) return;
    response.writeHead(200, {
      "Content-Type": "text/event-stream",
      "Cache-Control": "no-cache",
      Connection: "keep-alive",
    });
    for (const event of events) {
      if (response.destroyed || response.writableEnded) return;
      response.write(`data: ${event.data}\n\n`);
      await sleep(event.delay);
    }
    if (response.destroyed || response.writableEnded) return;
    response.write("data: [DONE]\n\n");
    response.end();
  };
  const server = createServer(async (request, response) => {
    const url = new URL(request.url ?? "/", "http://localhost");
    let body = "";
    for await (const chunk of request) body += chunk.toString();
    const record = { path: url.pathname, closed: false };
    records.push(record);
    response.on("error", () => {});
    request.on("error", () => {});
    response.on("close", () => {
      record.closed = true;
    });
    if (url.pathname === "/api/slow") return;
    if (url.pathname === "/api/sse") {
      await stream(response, [
        { data: '{"delta":"ALPHA-"}', delay: 900 },
        { data: '{"delta":"BETA-"}', delay: 900 },
        { data: '{"delta":"GAMMA"}', delay: 600 },
      ]);
      return;
    }
    if (url.pathname === "/api/sse-error") {
      response.writeHead(503, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ error: "provider down" }));
      return;
    }
    if (url.pathname === "/api/sse-json") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ message: "plain-json" }));
      return;
    }
    if (url.pathname === "/api/sse-slow") {
      response.writeHead(200, {
        "Content-Type": "text/event-stream",
        "Cache-Control": "no-cache",
        Connection: "keep-alive",
      });
      response.write('data: {"delta":"SLOW"}\n\n');
      return;
    }
    if (url.pathname === "/api/disconnect") {
      request.socket.destroy();
      return;
    }
    if (url.pathname === "/api/blocked-redirect") {
      response.writeHead(302, { Location: "/blocked" }).end();
      return;
    }
    if (url.pathname === "/api/loop") {
      response.writeHead(302, { Location: "/api/loop" }).end();
      return;
    }
    if (url.pathname === "/api/same") {
      response.writeHead(303, { Location: "/api/observe" }).end();
      return;
    }
    if (url.pathname === "/api/cross") {
      response
        .writeHead(307, {
          Location: `${cross}/api/observe?key=${encodeURIComponent(url.searchParams.get("key") ?? "")}`,
        })
        .end();
      return;
    }
    if (url.pathname === "/api/large") {
      response.writeHead(200);
      response.write("x".repeat(1024));
      response.end("x".repeat(1024));
      return;
    }
    if (url.pathname === "/api/declared-large") {
      response.writeHead(200, { "Content-Length": "9000" });
      response.end("x");
      return;
    }
    if (url.pathname === "/api/invalid-json") {
      response.end("not-json");
      return;
    }
    if (url.pathname === "/api/invalid-text") {
      response.end(Buffer.from([255]));
      return;
    }
    const form = new URLSearchParams(body);
    const observation = {
      method: request.method,
      header: request.headers["x-api-key"] === secret,
      bearer: request.headers.authorization === `Bearer ${secret}`,
      query: url.searchParams.get("key") === secret,
      form: form.get("key") === secret,
      hasAuthentication: Boolean(
        request.headers["x-api-key"] ||
        request.headers.authorization ||
        request.headers.cookie ||
        url.searchParams.has("key") ||
        form.has("key"),
      ),
      keep: form.get("keep"),
      body: url.pathname === "/api/echo" ? body : undefined,
    };
    response.writeHead(url.pathname === "/api/status" ? 429 : 200, {
      "Content-Type": "application/json",
      "X-Sol-Test": "native",
    });
    response.end(JSON.stringify(observation));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("本机 HTTP 服务未分配端口");
  return {
    origin: `http://127.0.0.1:${address.port}`,
    records,
    crossOrigin(value: string) {
      cross = value;
    },
    close: async () => {
      server.closeAllConnections();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
}
async function prepare(native: NativeSession, origin: string, extra?: string) {
  const path = join(native.root, "http-package");
  await mkdir(path);
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.name = "网络测试插件";
  manifest.permissions = ["http"];
  manifest.settingsSchema.fields.push(
    { key: "endpoint", type: "input", value: origin },
    { key: "service", type: "object", fields: [{ key: "token", type: "password" }] },
  );
  manifest.scopes = {
    http: [
      { originSetting: "endpoint", paths: ["/api/*"] },
      ...(extra ? [{ origin: extra, paths: ["/api/*"] }] : []),
    ],
  };
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
    const bridge=globalThis.__SOL_TRANSPORT__;
    bridge.subscribe(({type,payload})=>{if(type!=="invoke")return;
      const {invocationId,query}=payload.context;
      const result=bridge.invoke({requestId:"http",invocationId,method:"http.request",params:{request:{url:query,responseType:"json"}}});
      bridge.send({type:"complete",invocationId,result:{data:result}});
    });
    bridge.invoke({requestId:"ready",method:"commands.ready",params:{handlers:["copyInput"]}});
  })();`,
  );
  return path;
}
async function install(page: Page, path: string, permissions = ["http"]) {
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions });
}
async function open(page: Page, native: NativeSession) {
  const command = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "HTTP" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((page) => page.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(command.invocationId);
  return { view, invocationId: command.invocationId };
}
async function openStream(page: Page, native: NativeSession, query: string) {
  const command = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:stream`, query },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((page) => page.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.getByTestId("stream-invocation")).toContainText(command.invocationId);
  return { view, invocationId: command.invocationId };
}
function request(
  view: Page,
  invocationId: string | undefined,
  options: object,
  requestId = `http-${++sequence}`,
) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId, invocationId, method: "http.request", params: { request: options } },
  });
}
async function summary(page: Page) {
  return (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!;
}
test.afterEach(async ({ native }) => {
  const namespace = createHash("sha256")
    .update(toNamespacedPath(await realpath(native.root)).toLowerCase())
    .digest("hex");
  execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      cleanup,
      "-Prefix",
      `Sol/plugins/${namespace}/${pluginId}/`,
      "-Remove",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
});

test("原生网卡快照与系统地址一致，缺少授权不返回信息且 IP 选择保留地址族", async ({
  page,
  native,
}) => {
  const path = await prepare(native, "http://127.0.0.1");
  const manifestPath = join(path, "sol.plugin.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  manifest.permissions.push("network:interfaces");
  await writeFile(manifestPath, JSON.stringify(manifest));
  await install(page, path, []);
  let command = await open(page, native);
  const call = (method: string, params: object = {}, invocationId?: string) =>
    invoke<Reply>(command.view, "plugin_bridge", {
      request: { requestId: `network-${++sequence}`, invocationId, method, params },
    });
  expect(await call("network.interfaces")).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
  manifest.version = "0.2.0";
  await writeFile(manifestPath, JSON.stringify(manifest));
  await install(page, path, ["network:interfaces"]);
  command = await open(page, native);
  const reply = await call("network.interfaces");
  expect(reply.ok).toBe(true);
  const interfaces = reply.result as NetworkInterface[];
  const systemAddresses = JSON.parse(
    powershell(`
    $networkEntries = @([System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | ForEach-Object {
      if ($_.OperationalStatus -eq 'Up') {
        $_.GetIPProperties().UnicastAddresses | Where-Object { $_.DuplicateAddressDetectionState -in @('Preferred', 'Deprecated') } | ForEach-Object { $_.Address.ToString() }
      }
    })
    ConvertTo-Json -InputObject $networkEntries -Compress
  `),
  ) as string[];
  expect(systemAddresses.length).toBeGreaterThan(0);
  const actual = interfaces
    .filter((entry) => entry.up)
    .flatMap((entry) => entry.addresses.map((address) => address.address));
  for (const address of systemAddresses) expect(actual).toContain(address);
  const loopback = interfaces.find(
    (entry) =>
      entry.up && entry.loopback && entry.addresses.some((address) => address.family === "ipv4"),
  )!;
  expect(loopback).toBeDefined();
  expect(
    await call(
      "network.getLocalIp",
      { selection: { interfaceId: loopback.id, family: "ipv4" } },
      command.invocationId,
    ),
  ).toMatchObject({ ok: true, result: "127.0.0.1" });
  expect(await call("network.getLocalIp")).toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  if (loopback.addresses.some((address) => address.family === "ipv6")) {
    expect(
      await call(
        "network.getLocalIp",
        { selection: { interfaceId: loopback.id, family: "ipv6" } },
        command.invocationId,
      ),
    ).toMatchObject({ ok: true, result: "::1" });
  }
  const selected = await call("network.getLocalIp", { selection: {} }, command.invocationId);
  const usable = interfaces
    .filter((entry) => entry.up && !entry.loopback)
    .flatMap((entry) => entry.addresses.map((address) => address.address));
  if (usable.length) {
    expect(selected.ok).toBe(true);
    expect(usable).toContain(selected.result);
  } else expect(selected).toMatchObject({ ok: false, error: { code: "NOT_FOUND" } });
  expect(await call("host.getCapabilities", { features: ["network:interfaces"] })).toMatchObject({
    ok: true,
    result: [{ supported: true, authorized: true }],
  });
});

test("真实 UI、QuickJS 和设置页 HTTP 校验权限与范围，状态和失败均保留语义", async ({
  page,
  native,
}) => {
  const service = await server();
  try {
    const path = await prepare(native, service.origin);
    await install(page, path);
    const { view, invocationId } = await open(page, native);
    expect(
      await view.evaluate(async (url) => {
        try {
          await fetch(url);
          return true;
        } catch {
          return false;
        }
      }, `${service.origin}/api/direct`),
    ).toBe(false);
    expect(service.records.some((record) => record.path === "/api/direct")).toBe(false);
    expect(
      await request(view, invocationId, {
        url: `${service.origin}/api/status`,
        responseType: "json",
      }),
    ).toMatchObject({ ok: true, result: { status: 429, headers: { "x-sol-test": "native" } } });
    const count = service.records.length;
    expect(await request(view, invocationId, { url: `${service.origin}/blocked` })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    for (const url of [
      `${service.origin}/api/%252e/private`,
      `http://user:password@127.0.0.1:${new URL(service.origin).port}/api/echo`,
      "file:///C:/secret",
    ]) {
      expect(await request(view, invocationId, { url })).toMatchObject({
        ok: false,
        error: { code: "INVALID_ARGUMENT" },
      });
    }
    expect(service.records).toHaveLength(count);
    expect(
      await request(view, invocationId, {
        url: `${service.origin}/api/echo`,
        headers: { Host: "another.example" },
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
    expect(
      await request(view, invocationId, { url: `${service.origin}/api/blocked-redirect` }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    expect(service.records.some((record) => record.path === "/blocked")).toBe(false);
    expect(await request(view, invocationId, { url: `${service.origin}/api/loop` })).toMatchObject({
      ok: false,
      error: { code: "NETWORK_ERROR" },
    });
    for (const endpoint of ["large", "declared-large"])
      expect(
        await request(view, invocationId, {
          url: `${service.origin}/api/${endpoint}`,
          maxResponseBytes: 1000,
        }),
      ).toMatchObject({ ok: false, error: { code: "QUOTA_EXCEEDED" } });
    expect(
      await request(view, invocationId, {
        url: `${service.origin}/api/invalid-json`,
        responseType: "json",
      }),
    ).toMatchObject({ ok: false, error: { code: "PROVIDER_ERROR" } });
    expect(
      await request(view, invocationId, { url: `${service.origin}/api/invalid-text` }),
    ).toMatchObject({ ok: false, error: { code: "PROVIDER_ERROR" } });
    expect(
      await request(view, invocationId, {
        url: `${service.origin}/api/disconnect`,
        method: "POST",
        body: "side effect",
      }),
    ).toMatchObject({ ok: false, error: { code: "NETWORK_ERROR" } });
    expect(service.records.filter((record) => record.path === "/api/disconnect")).toHaveLength(1);
    expect(
      await request(view, invocationId, {
        url: `${service.origin}/api/echo`,
        method: "POST",
        body: null,
        responseType: "json",
      }),
    ).toMatchObject({ ok: true, result: { body: { body: "null" } } });
    const script = await invoke<{ data: Reply }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:copy-input`, query: `${service.origin}/api/echo` },
    });
    expect(script.data).toMatchObject({ ok: true, result: { status: 200 } });
    await invoke(page, "plugins_settings_open", { pluginId });
    const pages = () => native.browser.contexts()[0]!.pages();
    await expect
      .poll(() => pages().map((page) => page.url()))
      .toContainEqual(expect.stringContaining(`${pluginId}/dist/settings.html`));
    const settings = pages().find((page) => page.url().includes(`${pluginId}/dist/settings.html`))!;
    expect(await request(settings, undefined, { url: `${service.origin}/api/echo` })).toMatchObject(
      { ok: true, result: { status: 200 } },
    );
    await expect(invoke(view, "plugins_http_authorize", { pluginId })).rejects.toBeDefined();
  } finally {
    await service.close();
  }
});

test("安装预览后修改地址拒绝激活，未授予 HTTP 时页面和 helper 均不连接", async ({
  page,
  native,
}) => {
  const first = await server();
  const second = await server();
  try {
    const path = await prepare(native, first.origin);
    const draft = await invoke<{ token: string; scopes: { http: { origin: string }[] } }>(
      page,
      "plugins_prepare",
      { path },
    );
    expect(draft.scopes.http[0]?.origin).toBe(first.origin);
    await mkdir(join(native.root, "plugin-settings"), { recursive: true });
    await writeFile(
      join(native.root, "plugin-settings", `${pluginId}.json`),
      JSON.stringify({
        pluginId,
        revision: 1,
        values: { prefix: "", endpoint: second.origin },
        secretRefs: {},
      }),
    );
    await expect(
      invoke(page, "plugins_install", { token: draft.token, permissions: ["http"] }),
    ).rejects.toMatchObject({ code: "CONFLICT" });
    expect(
      (await invoke<PluginSummary[]>(page, "plugins_list")).some(
        (plugin) => plugin.id === pluginId,
      ),
    ).toBe(false);
    await install(page, path, []);
    const { view, invocationId } = await open(page, native);
    expect(await request(view, invocationId, { url: `${second.origin}/api/echo` })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    const script = await invoke<{ data: Reply }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:copy-input`, query: `${second.origin}/api/echo` },
    });
    expect(script.data).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    expect(first.records).toHaveLength(0);
    expect(second.records).toHaveLength(0);
  } finally {
    await first.close();
    await second.close();
  }
});

test("凭据由宿主注入三种位置，同源保留且跨 origin 重定向移除认证", async ({ page, native }) => {
  const first = await server();
  const second = await server();
  first.crossOrigin(second.origin);
  try {
    const path = await prepare(native, first.origin, second.origin);
    await install(page, path);
    await invoke(page, "plugins_secret", { pluginId, field, action: "set", value: secret });
    const { view, invocationId } = await open(page, native);
    expect(
      await invoke<Reply>(view, "plugin_bridge", {
        request: { requestId: "read-secret", method: "settings.getSecret", params: { field } },
      }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    const auth = [
      { secretField: field, placement: "header", name: "x-api-key" },
      { secretField: field, placement: "query", name: "key" },
      { secretField: field, placement: "form", name: "key" },
    ];
    expect(
      await request(view, invocationId, {
        url: `${first.origin}/api/observe`,
        method: "POST",
        body: { keep: "retained" },
        auth,
        responseType: "json",
      }),
    ).toMatchObject({
      ok: true,
      result: { body: { header: true, query: true, form: true, keep: "retained" } },
    });
    expect(
      await request(view, invocationId, {
        url: `${first.origin}/api/observe`,
        auth: [
          { secretField: field, placement: "header", name: "authorization", prefix: "Bearer " },
        ],
        responseType: "json",
      }),
    ).toMatchObject({ ok: true, result: { body: { bearer: true } } });
    expect(
      await request(view, invocationId, {
        url: `${first.origin}/api/same`,
        method: "POST",
        body: { keep: "retained" },
        auth,
        responseType: "json",
      }),
    ).toMatchObject({
      ok: true,
      result: { body: { method: "GET", header: true, query: true, form: false } },
    });
    expect(
      await request(view, invocationId, {
        url: `${first.origin}/api/cross`,
        method: "POST",
        headers: { Authorization: "caller authorization", Cookie: "caller cookie" },
        body: { keep: "retained", key: "caller-authentication" },
        auth,
        responseType: "json",
      }),
    ).toMatchObject({
      ok: true,
      result: { body: { method: "POST", hasAuthentication: false, keep: "retained" } },
    });
    expect(second.records).toHaveLength(1);
    const invalid = await request(view, invocationId, {
      url: `${first.origin}/api/echo`,
      auth: [{ secretField: "undeclared", placement: "query", name: "key" }],
    });
    expect(invalid).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
    expect(JSON.stringify(invalid)).not.toContain(secret);
  } finally {
    await first.close();
    await second.close();
  }
});

test("服务地址变更需宿主确认，取消不授权且重启保留已确认的范围", async ({ page, native }) => {
  test.setTimeout(90_000);
  const first = await server();
  const second = await server();
  try {
    const path = await prepare(native, first.origin);
    await install(page, path);
    let host = page;
    let command = await open(host, native);
    expect(
      await request(command.view, command.invocationId, { url: `${first.origin}/api/echo` }),
    ).toMatchObject({ ok: true, result: { status: 200 } });
    const current = await summary(host);
    await invoke(host, "plugins_settings_save", {
      pluginId,
      expectedRevision: current.settings.revision,
      values: { ...current.settings.values, endpoint: second.origin },
    });
    expect(
      await request(command.view, command.invocationId, { url: `${second.origin}/api/echo` }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    await invoke(host, "commands_run", { commandId: "sol:plugins" });
    await host
      .getByRole("complementary", { name: "插件列表", exact: true })
      .getByRole("button", { name: "网络测试插件", exact: true })
      .click();
    const article = host.getByRole("article").filter({ hasText: "网络测试插件" });
    await article.getByRole("tab", { name: "权限", exact: true }).click();
    await expect(article).toContainText(second.origin);
    const authorize = article.getByRole("button", { name: "授权网络访问", exact: true });
    await authorize.click();
    const confirm = (button: number) =>
      execute(
        "powershell.exe",
        [
          "-NoProfile",
          "-File",
          confirmDialog,
          "-ProcessId",
          String(native.pid),
          "-Title",
          "授权插件网络访问",
          "-ButtonId",
          String(button),
        ],
        { windowsHide: true, timeout: 15_000 },
      );
    await confirm(2);
    // 取消后按钮恢复可用才代表本轮授权调用已结束，避免下一次授权与其收尾重叠。
    await expect(authorize).toBeEnabled();
    // 授权失败提示由系统通知承担，页面不再渲染 DOM role=alert（见插件视图记录）。
    await expect.poll(async () => (await summary(host)).http?.authorized).toBe(false);
    expect(second.records).toHaveLength(0);
    await authorize.click();
    await confirm(1);
    await expect.poll(async () => (await summary(host)).http?.authorized).toBe(true);
    await expect(authorize).toBeEnabled();
    command = await open(host, native);
    expect(
      await request(command.view, command.invocationId, { url: `${second.origin}/api/echo` }),
    ).toMatchObject({ ok: true, result: { status: 200 } });
    host = await native.restart();
    command = await open(host, native);
    expect(
      await request(command.view, command.invocationId, { url: `${second.origin}/api/echo` }),
    ).toMatchObject({ ok: true, result: { status: 200 } });
    expect(
      await request(command.view, command.invocationId, { url: `${first.origin}/api/echo` }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
  } finally {
    await first.close();
    await second.close();
  }
});

test("SDK 取消和 invocation 替换停止真实连接，宿主执行三十秒总超时", async ({ page, native }) => {
  test.setTimeout(90_000);
  const service = await server();
  try {
    const path = await prepare(native, service.origin);
    await install(page, path);
    let { view, invocationId } = await open(page, native);
    const cancelled = view.evaluate(
      async ({ url, invocationId }) => {
        const { sol } = await import(new URL("sdk.mjs", location.href).href);
        const controller = new AbortController();
        (globalThis as typeof globalThis & { testAbort: AbortController }).testAbort = controller;
        try {
          await sol.http.request({ url }, { invocationId, signal: controller.signal });
          return "resolved";
        } catch (error) {
          return (error as { code: string }).code;
        }
      },
      { url: `${service.origin}/api/slow`, invocationId },
    );
    await expect.poll(() => service.records.length).toBe(1);
    await view.evaluate(() =>
      (globalThis as typeof globalThis & { testAbort: AbortController }).testAbort.abort(),
    );
    expect(await cancelled).toBe("CANCELLED");
    await expect.poll(() => service.records[0]?.closed).toBe(true);
    const replaced = request(view, invocationId, { url: `${service.origin}/api/slow` });
    await expect.poll(() => service.records.length).toBe(2);
    ({ view, invocationId } = await open(page, native));
    // open() invokes the same command with input, replacing the previous invocation.
    expect(await replaced).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
    await expect.poll(() => service.records[1]?.closed).toBe(true);
    expect(await request(view, invocationId, { url: `${service.origin}/api/slow` })).toMatchObject({
      ok: false,
      error: { code: "TIMEOUT" },
    });
    await expect.poll(() => service.records[2]?.closed).toBe(true);
  } finally {
    await service.close();
  }
});

test("SDK 流式请求增量显示、最终对账并处理非 2xx、非 SSE 回退、空闲超时与取消", async ({
  page,
  native,
}) => {
  test.setTimeout(90_000);
  const service = await server();
  const slow = () => service.records.filter((record) => record.path === "/api/sse-slow").at(-1);
  try {
    const path = await prepare(native, service.origin);
    await install(page, path);
    let { view } = await openStream(page, native, `${service.origin}/api/sse`);
    const delta = view.getByTestId("stream-delta");
    const state = view.getByTestId("stream-state");
    // 第一批增量在 Promise resolve 之前可见，最终文本仍为空。
    await expect(delta).toContainText("ALPHA-");
    expect(await state.getAttribute("data-streaming")).toBe("true");
    await expect(view.getByTestId("stream-final")).toHaveText("");
    await expect(state).toHaveText("done");
    await expect(view.getByTestId("stream-status")).toContainText("200");
    await expect(view.getByTestId("stream-final")).toHaveText("ALPHA-BETA-GAMMA");
    await expect(delta).toHaveText("ALPHA-BETA-GAMMA");
    // 非 2xx 不发送增量，状态码和错误体由插件展示。
    ({ view } = await openStream(page, native, `${service.origin}/api/sse-error`));
    await expect(view.getByTestId("stream-error")).toContainText("HTTP 503");
    await expect(view.getByTestId("stream-error")).toContainText("provider down");
    await expect(view.getByTestId("stream-state")).toHaveText("error");
    await expect(view.getByTestId("stream-delta")).toHaveText("");
    // 2xx 非 SSE：无增量，按普通 JSON 响应回退解析。
    ({ view } = await openStream(page, native, `${service.origin}/api/sse-json`));
    await expect(view.getByTestId("stream-fallback")).toHaveText("plain-json");
    await expect(view.getByTestId("stream-final")).toHaveText("");
    await expect(view.getByTestId("stream-state")).toHaveText("done");
    // 空闲超时：首条事件后不再有数据，宿主按 idleTimeoutMs 返回 TIMEOUT。
    ({ view } = await openStream(page, native, `${service.origin}/api/sse-slow?idle=1000`));
    await expect(view.getByTestId("stream-delta")).toContainText("SLOW");
    await expect(view.getByTestId("stream-error")).toContainText("TIMEOUT", { timeout: 15_000 });
    await expect(view.getByTestId("stream-state")).toHaveText("error");
    await expect.poll(() => slow()?.closed).toBe(true);
    // 取消：AbortSignal 经 SDK 发送 bridge.cancel，连接不再悬挂。
    ({ view } = await openStream(page, native, `${service.origin}/api/sse-slow?idle=60000`));
    await expect(view.getByTestId("stream-delta")).toContainText("SLOW");
    await expect(view.getByTestId("stream-cancel")).toBeEnabled();
    await view.getByTestId("stream-cancel").click();
    await expect(view.getByTestId("stream-error")).toContainText("CANCELLED");
    await expect(view.getByTestId("stream-state")).toHaveText("error");
    await expect.poll(() => slow()?.closed).toBe(true);
  } finally {
    await service.close();
  }
});
