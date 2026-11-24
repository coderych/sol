import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { ProcessEntry, ProcessRef, TerminateResult } from "@sol/core";
import { expect, invoke, powershell, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const sdk = fileURLToPath(new URL("../../../packages/sdk/dist/index.mjs", import.meta.url));
const compiler = fileURLToPath(new URL("../../fixtures/process-probe.ps1", import.meta.url));
const pluginId = "com.sol.test-process";
type Reply<T> = { ok: boolean; result?: T; error?: { code: string; message: string } };
let sequence = 0;

async function prepare(native: NativeSession, permissions: string[]) {
  const path = join(native.root, "process-package");
  await mkdir(path);
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  await cp(sdk, join(path, "dist/sdk.mjs"));
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = permissions;
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  await writeFile(
    join(path, "dist/actions.js"),
    `(function(){
      const bridge=globalThis.__SOL_TRANSPORT__;
      bridge.subscribe(({type,payload})=>{if(type!=="invoke")return;
        const {invocationId,query}=payload.context;
        const result=bridge.invoke({requestId:"list",method:"process.list",params:{query:{name:query}}});
        bridge.send({type:"complete",invocationId,result:{data:result}});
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
  const command = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: "process" },
  });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((page) => page.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((page) => page.url().includes(`${pluginId}/dist/index.html`))!;
  await expect(view.locator("pre")).toContainText(command.invocationId);
  return { view, invocationId: command.invocationId };
}
function call<T>(view: Page, invocationId: string | undefined, method: string, params: object) {
  return invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `process-${++sequence}`, invocationId, method, params },
  });
}
async function probe(native: NativeSession, ignore = false) {
  const executable = join(native.root, "SolProcessProbe.exe");
  execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-File", compiler, executable], {
    windowsHide: true,
    timeout: 15_000,
  });
  const child = spawn(executable, ignore ? ["ignore-close"] : [], { windowsHide: true });
  child.on("error", () => undefined);
  await expect
    .poll(() => readFile(join(native.root, "process.ready"), "utf8").catch(() => null))
    .not.toBeNull();
  const ports = (await readFile(join(native.root, "process.ready"), "utf8")).split(",").map(Number);
  return { child, ports };
}
function stop(child: ChildProcess) {
  if (child.pid && child.exitCode === null) child.kill();
}
async function entries(view: Page, query: object = {}) {
  const reply = await call<ProcessEntry[]>(view, undefined, "process.list", { query });
  expect(reply.ok).toBe(true);
  return reply.result!;
}

test("真实进程与 IPv4/IPv6 TCP/UDP 端口快照，权限隔离及 UI/QuickJS 查询", async ({
  page,
  native,
}) => {
  const { child, ports } = await probe(native);
  try {
    const path = await prepare(native, ["process:list"]);
    await install(page, path, []);
    let command = await open(page, native);
    expect(await call(command.view, undefined, "process.list", { query: {} })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    const manifestPath = join(path, "sol.plugin.json");
    const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
    manifest.version = "0.1.1";
    await writeFile(manifestPath, JSON.stringify(manifest));
    await install(page, path, ["process:list"]);
    command = await open(page, native);
    const processes = await entries(command.view, { name: "solprocessprobe" });
    const entry = processes.find((entry) => entry.pid === child.pid)!;
    expect(entry).toMatchObject({
      executableName: "SolProcessProbe.exe",
      portsAvailable: true,
      terminationAllowed: true,
    });
    expect(entry.memoryBytes).toBeGreaterThan(0);
    expect(entry.startedAt).toBe(
      `windows-filetime:${powershell(`(Get-Process -Id ${child.pid}).StartTime.ToUniversalTime().ToFileTimeUtc().ToString()`)}`,
    );
    for (const [index, port] of ports.entries()) {
      if (port === 0) continue;
      const address = index < 2 ? "127.0.0.1" : "::1";
      const protocol = index % 2 === 0 ? "tcp" : "udp";
      expect(entry.ports).toContainEqual({ port, protocol, address });
      expect((await entries(command.view, { port })).map((entry) => entry.pid)).toContain(
        child.pid,
      );
    }
    const fromSdk = await command.view.evaluate(async () => {
      const url = new URL("./sdk.mjs", location.href).href;
      const sdk = await import(/* @vite-ignore */ url);
      return sdk.sol.process.list({ name: "SolProcessProbe" });
    });
    expect(fromSdk).toContainEqual(entry);
    const script = await invoke<{ data: Reply<ProcessEntry[]> }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:copy-input`, query: "SolProcessProbe" },
    });
    expect(script.data.ok).toBe(true);
    expect(script.data.result).toContainEqual(entry);
    for (const query of [{ port: 0 }, { port: 65536 }, { port: "80" }, { name: "x".repeat(257) }])
      expect(await call(command.view, undefined, "process.list", { query })).toMatchObject({
        ok: false,
        error: { code: "INVALID_ARGUMENT" },
      });
    expect(await entries(command.view, { name: "not-a-real-sol-process-name" })).toEqual([]);
  } finally {
    stop(child);
  }
});

test("进程结束复核出生标识，正常关闭与强制结束输出真实退出结果", async ({ page, native }) => {
  const { child } = await probe(native);
  const worker = spawn(process.execPath, ["-e", "setInterval(()=>{},1000)"], { windowsHide: true });
  try {
    const path = await prepare(native, ["process:list", "process:terminate"]);
    await install(page, path, ["process:list"]);
    let command = await open(page, native);
    let entry = (await entries(command.view)).find((entry) => entry.pid === child.pid)!;
    expect(
      await call(command.view, command.invocationId, "process.terminate", {
        process: { pid: entry.pid, startedAt: entry.startedAt },
        mode: "force",
      }),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    expect(child.exitCode).toBeNull();
    const manifestPath = join(path, "sol.plugin.json");
    const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
    manifest.version = "0.1.1";
    await writeFile(manifestPath, JSON.stringify(manifest));
    await install(page, path, ["process:list", "process:terminate"]);
    command = await open(page, native);
    entry = (await entries(command.view)).find((entry) => entry.pid === child.pid)!;
    const reference = { pid: entry.pid, startedAt: entry.startedAt };
    const terminate = (reference: ProcessRef, mode: string) =>
      call<TerminateResult>(command.view, command.invocationId, "process.terminate", {
        process: reference,
        mode,
      });
    const birth = BigInt(entry.startedAt.split(":")[1]!);
    expect(
      await terminate({ ...reference, startedAt: `windows-filetime:${birth + 1n}` }, "force"),
    ).toMatchObject({ ok: false, error: { code: "TARGET_CHANGED" } });
    expect(child.exitCode).toBeNull();
    expect(await terminate({ ...reference, startedAt: "$(bad)" }, "force")).toMatchObject({
      ok: false,
      error: { code: "INVALID_ARGUMENT" },
    });
    expect(await terminate(reference, "unknown")).toMatchObject({
      ok: false,
      error: { code: "INVALID_ARGUMENT" },
    });
    expect(
      await call(command.view, undefined, "process.terminate", {
        process: reference,
        mode: "force",
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_CONTEXT" } });
    const host = (await entries(command.view)).find((entry) => entry.pid === native.pid)!;
    expect(host.terminationAllowed).toBe(false);
    expect(await terminate({ pid: host.pid, startedAt: host.startedAt }, "force")).toMatchObject({
      ok: true,
      result: { terminated: false, shell: "powershell" },
    });
    expect(await terminate(reference, "graceful")).toEqual({
      ok: true,
      result: { terminated: true },
      requestId: expect.any(String),
    });
    await expect.poll(() => child.exitCode).not.toBeNull();
    expect(await readFile(join(native.root, "process.closed"), "utf8")).toBe("closed");
    expect(await terminate(reference, "force")).toMatchObject({
      ok: false,
      error: { code: "TARGET_UNAVAILABLE" },
    });
    const background = (await entries(command.view)).find((entry) => entry.pid === worker.pid)!;
    const backgroundRef = { pid: background.pid, startedAt: background.startedAt };
    const graceful = await terminate(backgroundRef, "graceful");
    expect(graceful).toMatchObject({
      ok: true,
      result: {
        terminated: false,
        shell: "powershell",
        manualCommand: expect.stringContaining(`Get-Process -Id ${worker.pid}`),
      },
    });
    expect(worker.exitCode).toBeNull();
    expect(await terminate(backgroundRef, "force")).toMatchObject({
      ok: true,
      result: { terminated: true },
    });
    await expect.poll(() => worker.exitCode).not.toBeNull();
  } finally {
    stop(child);
    stop(worker);
  }
});

test("拒绝关闭的窗口不伪报退出，替换调用取消等待，强制结束独立授权目标", async ({
  page,
  native,
}) => {
  const { child } = await probe(native, true);
  try {
    const path = await prepare(native, ["process:list", "process:terminate"]);
    await install(page, path, ["process:list", "process:terminate"]);
    const command = await open(page, native);
    const entry = (await entries(command.view, { name: "SolProcessProbe" })).find(
      (entry) => entry.pid === child.pid,
    )!;
    const reference = { pid: entry.pid, startedAt: entry.startedAt };
    const terminate = (invocationId: string, mode: string) =>
      call<TerminateResult>(command.view, invocationId, "process.terminate", {
        process: reference,
        mode,
      });
    expect(await terminate(command.invocationId, "graceful")).toMatchObject({
      ok: true,
      result: { terminated: false, reason: expect.stringContaining("三秒") },
    });
    expect(child.exitCode).toBeNull();
    const pending = terminate(command.invocationId, "graceful");
    const replacement = await invoke<{ invocationId: string }>(page, "plugins_run", {
      request: { commandId: `${pluginId}:inspect`, query: "replacement" },
    });
    expect(await pending).toMatchObject({
      ok: false,
      error: { code: expect.stringMatching(/CANCELLED|INVALID_CONTEXT/) },
    });
    expect(child.exitCode).toBeNull();
    expect(await terminate(replacement.invocationId, "force")).toMatchObject({
      ok: true,
      result: { terminated: true },
    });
    await expect.poll(() => child.exitCode).not.toBeNull();
    await expect(readFile(join(native.root, "process.closed"), "utf8")).rejects.toBeDefined();
  } finally {
    stop(child);
  }
});
