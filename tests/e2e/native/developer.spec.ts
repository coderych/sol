import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createServer } from "node:http";
import type { PluginSummary } from "@sol/core";
import { test, expect, invoke, powershell } from "../support/native-host";

const execute = promisify(execFile);
const folderSelector = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
const confirmDialog = fileURLToPath(new URL("../../fixtures/confirm-dialog.ps1", import.meta.url));
const developerId = "com.sol.developer-tools";
const installEnvironment: NodeJS.ProcessEnv = {
  ...process.env,
  CI: "true",
  npm_config_registry: "https://registry.npmjs.org",
  npm_config_fetch_retries: "0",
};
// 原生构建测试只使用公开 registry；不继承本机可能已关闭的代理服务。
delete installEnvironment.HTTP_PROXY;
delete installEnvironment.HTTPS_PROXY;

test.use({ preserveClipboard: true });

test("随应用提供的开发工具从空目录生成并构建混合插件", async ({ page, native }) => {
  test.setTimeout(300_000);
  const installed = await invoke<PluginSummary[]>(page, "plugins_list");
  expect(installed.find((plugin) => plugin.id === developerId)).toMatchObject({ official: true });
  await invoke(page, "plugins_run", {
    request: { commandId: `${developerId}:develop`, query: "developer" },
  });
  const views = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((view) => view.url().includes(`${developerId}/dist/index.html`));
  await expect.poll(() => views().length).toBe(1);
  const view = views()[0]!;
  await expect(view.getByRole("heading", { name: "创建或导入插件" })).toBeVisible();
  const project = join(native.root, "generated");
  await mkdir(project);
  await view.getByRole("button", { name: "选择工程目录", exact: true }).click();
  await expect(view.getByRole("button", { name: "选择工程目录", exact: true })).toBeDisabled();
  const selection = await execute(
    "powershell.exe",
    ["-NoProfile", "-File", folderSelector, String(native.pid), project],
    { windowsHide: true, timeout: 15_000 },
  ).catch(async (cause) => {
    throw new Error(
      `${cause.stdout ?? ""}\n${cause.stderr ?? cause}\n${await view.locator("body").innerText()}`,
    );
  });
  await expect(view.getByText(project, { exact: true }))
    .toBeVisible()
    .catch(async (cause) => {
      throw new Error(`${selection.stdout}\n${cause}\n${await view.locator("body").innerText()}`);
    });
  await view.getByRole("button", { name: "创建工程", exact: true }).click();
  await expect(view.getByRole("status")).toContainText("工程已创建");
  expect(await readdir(project)).toContain("vendor");
  const manifest = JSON.parse(await readFile(join(project, "sol.plugin.json"), "utf8"));
  expect(manifest.commands.map((command: { type: string }) => command.type)).toEqual([
    "script",
    "ui",
  ]);
  await view.getByRole("button", { name: "创建工程", exact: true }).click();
  await expect(view.getByRole("alert")).toContainText("目标目录必须为空");
  await execute("vp.exe", ["install"], {
    cwd: project,
    windowsHide: true,
    timeout: 180_000,
    env: installEnvironment,
  }).catch((cause) => {
    throw new Error(`${cause.stdout ?? ""}\n${cause.stderr ?? cause}`);
  });
  await execute("vp.exe", ["run", "build"], { cwd: project, windowsHide: true, timeout: 60_000 });
  await execute("vp.exe", ["run", "typecheck"], {
    cwd: project,
    windowsHide: true,
    timeout: 30_000,
  });
  await view.getByRole("button", { name: "校验构建产物", exact: true }).click();
  await expect(view.getByRole("status")).toContainText("校验通过");
  const confirm = (buttonId: number) =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-File",
        confirmDialog,
        String(native.pid),
        "注册开发插件并授权",
        String(buttonId),
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  await view.getByRole("button", { name: "注册并授权", exact: true }).click();
  await confirm(2).catch(async (cause) => {
    throw new Error(
      `${cause.stdout ?? ""}\n${cause.stderr ?? cause}\n${await view.locator("body").innerText()}`,
    );
  });
  await expect(view.getByRole("alert")).toContainText("已取消开发注册");
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).some(
      (plugin) => plugin.id === manifest.id,
    ),
  ).toBe(false);
  await view.getByRole("button", { name: "注册并授权", exact: true }).click();
  await confirm(1);
  await expect(view.getByRole("status")).toContainText(`已注册 ${manifest.id}`);
  const registered = (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === manifest.id,
  )!;
  expect(registered.permissions).toEqual(["clipboard:write"]);
  const script = join(project, "dist/actions.js");
  const originalScript = await readFile(script, "utf8");
  await writeFile(script, "import 'missing';");
  await view.getByRole("button", { name: "重载开发插件", exact: true }).click();
  await expect(view.getByRole("alert")).not.toBeEmpty();
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find(
      (plugin) => plugin.id === manifest.id,
    )?.version,
  ).toBe("0.1.0");
  await writeFile(script, originalScript);
  manifest.permissions.push("files:read");
  await writeFile(join(project, "sol.plugin.json"), JSON.stringify(manifest));
  await view.getByRole("button", { name: "重载开发插件", exact: true }).click();
  await expect(view.getByRole("alert")).toContainText("重载不能变更授权范围");
  manifest.permissions.pop();
  manifest.version = "0.2.0";
  manifest.settingsVersion = 2;
  manifest.settingsSchema.properties.newFlag = { type: "boolean" };
  manifest.settingsSchema.required.push("newFlag");
  manifest.settingsDefaults.newFlag = false;
  await writeFile(join(project, "sol.plugin.json"), JSON.stringify(manifest));
  await view.getByRole("button", { name: "重载开发插件", exact: true }).click();
  await expect(view.getByRole("status")).toContainText("开发插件已重载");
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find(
      (plugin) => plugin.id === manifest.id,
    )?.version,
  ).toBe("0.2.0");
  const upgradedSettings = (await invoke<PluginSummary[]>(page, "plugins_list")).find(
    (plugin) => plugin.id === manifest.id,
  )!.settings;
  expect(upgradedSettings).toMatchObject({
    revision: registered.settings.revision + 1,
    values: { ...registered.settings.values, newFlag: false },
  });
  const output = join(native.root, "packages");
  await mkdir(output);
  await view.getByRole("button", { name: "选择输出目录", exact: true }).click();
  await execute(
    "powershell.exe",
    ["-NoProfile", "-File", folderSelector, String(native.pid), output],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect(view.getByText(output, { exact: true })).toBeVisible();
  await view.getByRole("button", { name: "打包插件", exact: true }).click();
  await expect(view.getByRole("status")).toContainText("插件包已保存");
  const archive = join(output, `${manifest.id}-${manifest.version}.zip`);
  const packageBytes = await readFile(archive);
  expect(packageBytes.subarray(0, 4)).toEqual(Buffer.from([80, 75, 3, 4]));
  await view.getByRole("button", { name: "打包插件", exact: true }).click();
  await expect(view.getByRole("alert")).toContainText("目标已存在");
  expect(await readFile(archive)).toEqual(packageBytes);
  await view.getByRole("button", { name: "另存插件包", exact: true }).click();
  await execute(
    "powershell.exe",
    ["-NoProfile", "-File", folderSelector, String(native.pid), "", "2"],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect(view.getByRole("status")).toContainText("已取消另存");
  const exported = join(output, "exported.zip");
  await view.getByRole("button", { name: "另存插件包", exact: true }).click();
  await execute(
    "powershell.exe",
    ["-NoProfile", "-File", folderSelector, String(native.pid), exported],
    { windowsHide: true, timeout: 15_000 },
  ).catch((cause) => {
    throw new Error(`${cause.stdout ?? ""}\n${cause.stderr ?? cause}`);
  });
  await expect(view.getByRole("status")).toContainText("已另存为");
  expect(await readFile(exported)).toEqual(packageBytes);
  await invoke(page, "plugins_run", {
    request: { commandId: `${manifest.id}:copy-input`, query: "生成插件的真实脚本调用" },
  });
  expect(powershell("Get-Clipboard -Raw")).toBe("生成插件的真实脚本调用");
  await invoke(page, "plugins_run", {
    request: { commandId: `${manifest.id}:inspect`, query: "生成插件的真实页面调用" },
  });
  const generatedView = native.browser
    .contexts()[0]!
    .pages()
    .find((page) => page.url().includes(`${manifest.id}/dist/index.html`))!;
  await expect(generatedView.getByRole("heading", { name: "查看输入" })).toBeVisible();
  await expect(generatedView.locator("pre")).toContainText("生成插件的真实页面调用");
  // 重启只读已激活副本，不从作者工程重新执行未经校验的构建。
  await writeFile(script, "import 'missing';");
  const restarted = await native.restart();
  expect(
    (await invoke<PluginSummary[]>(restarted, "plugins_list")).find(
      (plugin) => plugin.id === manifest.id,
    )?.version,
  ).toBe("0.2.0");
  await writeFile(script, originalScript);
  const draft = await invoke<{ token: string }>(restarted, "plugins_prepare", { path: archive });
  await invoke(restarted, "plugins_install", { token: draft.token, permissions: [] });
  expect(
    (await invoke<PluginSummary[]>(restarted, "plugins_list")).find(
      (plugin) => plugin.id === manifest.id,
    )!.settings,
  ).toEqual(upgradedSettings);
  expect(
    (await invoke<PluginSummary[]>(restarted, "plugins_list")).some(
      (plugin) => plugin.id === manifest.id,
    ),
  ).toBe(true);
});

for (const template of ["script", "ui"] as const) {
  test(`${template} 独立模板从空目录生成后可构建、安装并实际调用`, async ({ page, native }) => {
    test.setTimeout(240_000);
    const { invocationId } = await invoke<{ invocationId: string }>(page, "plugins_run", {
      request: { commandId: `${developerId}:develop`, query: "developer" },
    });
    const view = native.browser
      .contexts()[0]!
      .pages()
      .find((view) => view.url().includes(`${developerId}/dist/index.html`))!;
    const project = join(native.root, `generated-${template}`);
    await mkdir(project);
    const selecting = invoke<{ ok: boolean; result: { pathToken: string }[] }>(
      view,
      "plugin_bridge",
      {
        request: {
          requestId: "select-template",
          invocationId,
          method: "files.select",
          params: { options: { mode: "directory", access: "read-write" } },
        },
      },
    );
    await execute(
      "powershell.exe",
      ["-NoProfile", "-File", folderSelector, String(native.pid), project],
      {
        windowsHide: true,
        timeout: 15_000,
      },
    );
    const selected = await selecting;
    expect(selected.ok).toBe(true);
    const rootToken = selected.result[0]!.pathToken;
    const id = `com.sol.generated-${template}`;
    expect(
      await invoke(view, "plugin_bridge", {
        request: {
          requestId: "create-template",
          invocationId,
          method: "developer.createProject",
          params: { project: { rootToken, template, id, name: `Generated ${template}` } },
        },
      }),
    ).toMatchObject({ ok: true });
    await execute("vp.exe", ["install"], {
      cwd: project,
      windowsHide: true,
      timeout: 180_000,
      env: installEnvironment,
    });
    await execute("vp.exe", ["run", "build"], { cwd: project, windowsHide: true, timeout: 60_000 });
    await execute("vp.exe", ["run", "typecheck"], {
      cwd: project,
      windowsHide: true,
      timeout: 30_000,
    });
    expect(
      await invoke(view, "plugin_bridge", {
        request: {
          requestId: "validate-template",
          invocationId,
          method: "developer.validate",
          params: { rootToken },
        },
      }),
    ).toMatchObject({ ok: true, result: [] });
    const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: project });
    await invoke(page, "plugins_install", {
      token: draft.token,
      permissions: template === "script" ? ["clipboard:write"] : [],
    });
    const query = `generated ${template} native invocation`;
    await invoke(page, "plugins_run", {
      request: { commandId: `${id}:${template === "script" ? "copy-input" : "inspect"}`, query },
    });
    if (template === "script") expect(powershell("Get-Clipboard -Raw")).toBe(query);
    else {
      const content = native.browser
        .contexts()[0]!
        .pages()
        .find((view) => view.url().includes(`${id}/dist/index.html`))!;
      await expect(content.getByRole("heading", { name: "查看输入" })).toBeVisible();
      await expect(content.locator("pre")).toContainText(query);
    }
  });
}

test("取消开发授权不提交，本机来源重定向拒绝且离线重启仍可运行", async ({ page, native }) => {
  test.setTimeout(90_000);
  const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
  const requestPaths: string[] = [];
  let redirect = false;
  const server = createServer(async (request, response) => {
    const path = request.url ?? "";
    requestPaths.push(path);
    if (redirect) {
      response.writeHead(302, { Location: "http://example.com/not-allowed" }).end();
      return;
    }
    if (!/^\/(dist|assets)\/[\w./-]+$/.test(path) || path.includes("..")) {
      response.writeHead(404).end();
      return;
    }
    try {
      response.end(await readFile(join(fixture, path.slice(1))));
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("未分配本机端口");
    const origin = `http://127.0.0.1:${address.port}`;
    const command = await invoke<{ invocationId: string }>(page, "plugins_run", {
      request: { commandId: `${developerId}:develop`, query: "developer" },
    });
    const views = () =>
      native.browser
        .contexts()[0]!
        .pages()
        .filter((view) => view.url().includes(`${developerId}/dist/index.html`));
    await expect.poll(() => views().length).toBe(1);
    const view = views()[0]!;
    const bridge = (id: string, method: string, params: object = {}) =>
      invoke<{ ok: boolean; result?: unknown; error?: { code: string } }>(view, "plugin_bridge", {
        request: { requestId: id, invocationId: command.invocationId, method, params },
      });
    const selecting = bridge("select", "files.select", {
      options: { mode: "directory", access: "read" },
    });
    await execute(
      "powershell.exe",
      ["-NoProfile", "-File", folderSelector, String(native.pid), fixture],
      { windowsHide: true, timeout: 15_000 },
    );
    const selection = await selecting;
    expect(selection.ok).toBe(true);
    const rootToken = (selection.result as { pathToken: string }[])[0]!.pathToken;
    const confirm = (button: number) =>
      execute(
        "powershell.exe",
        [
          "-NoProfile",
          "-File",
          confirmDialog,
          String(native.pid),
          "注册开发插件并授权",
          String(button),
        ],
        { windowsHide: true, timeout: 15_000 },
      );
    const cancelled = bridge("cancelled-register", "developer.register", {
      rootToken,
      origin: null,
    });
    await confirm(0);
    expect(
      await bridge("cancel", "bridge.cancel", { requestId: "cancelled-register" }),
    ).toMatchObject({ ok: true });
    await confirm(1);
    expect(await cancelled).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
    expect(
      (await invoke<PluginSummary[]>(page, "plugins_list")).some(
        (plugin) => plugin.id === "com.sol.test-toolbox",
      ),
    ).toBe(false);
    const registered = bridge("register", "developer.register", { rootToken, origin });
    await confirm(1);
    expect(await registered).toMatchObject({ ok: true, result: "com.sol.test-toolbox" });
    expect(requestPaths).toContain("/dist/actions.js");
    expect(requestPaths.every((path) => /^\/(dist|assets)\//.test(path))).toBe(true);
    redirect = true;
    expect(
      await bridge("reload", "developer.reload", { pluginId: "com.sol.test-toolbox" }),
    ).toMatchObject({ ok: false, error: { code: "NETWORK_ERROR" } });
  } finally {
    server.closeAllConnections();
    await new Promise<void>((resolve, reject) =>
      server.close((error) => (error ? reject(error) : resolve())),
    );
  }
  const restarted = await native.restart();
  await invoke(restarted, "plugins_run", {
    request: { commandId: "com.sol.test-toolbox:inspect", query: "离线快照" },
  });
  const view = native.browser
    .contexts()[0]!
    .pages()
    .find((page) => page.url().includes("com.sol.test-toolbox/dist/"))!;
  await expect(view.locator("pre")).toContainText("离线快照");
});
