import { execFile, spawn } from "node:child_process";
import { get as httpGet } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { PluginInstallDraft, PluginMarketSnapshot, PluginSummary } from "@sol/core";
import { test, expect, invoke } from "../support/native-host";

const execute = promisify(execFile);
const folderSelector = fileURLToPath(new URL("../../fixtures/select-folder.ps1", import.meta.url));
const confirmDialog = fileURLToPath(new URL("../../fixtures/confirm-dialog.ps1", import.meta.url));
const developerId = "com.sol.developer-tools";
const projectId = "com.example.hmr-demo";
const installEnvironment: NodeJS.ProcessEnv = {
  ...process.env,
  npm_config_fetch_retries: "0",
};
delete installEnvironment.HTTP_PROXY;
delete installEnvironment.HTTPS_PROXY;

async function confirm(pid: number, title: string): Promise<void> {
  await execute("powershell.exe", ["-NoProfile", "-File", confirmDialog, String(pid), title, "1"], {
    windowsHide: true,
    timeout: 15_000,
  });
}

async function waitPort(port: number, timeout = 60_000): Promise<void> {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const ready = await new Promise<boolean>((resolve) => {
      const request = httpGet(
        { host: "127.0.0.1", port, path: "/", timeout: 5_000 },
        (response) => {
          response.resume();
          resolve(response.statusCode === 200);
        },
      );
      request.once("error", () => resolve(false));
      request.once("timeout", () => {
        request.destroy();
        resolve(false);
      });
    });
    if (ready) return;
    await new Promise((resolve) => setTimeout(resolve, 300));
  }
  throw new Error(`开发服务器端口 ${port} 未就绪`);
}

test("开发者工具创建工程并通过开发服务器 HMR 预览", async ({ page, native }) => {
  test.setTimeout(600_000);
  const market = await invoke<PluginMarketSnapshot>(page, "plugins_market", { refresh: true });
  const offer = market.plugins.find((plugin) => plugin.id === developerId)?.offers[0];
  expect(offer).toBeTruthy();
  const draft = await invoke<PluginInstallDraft>(page, "plugins_market_prepare", {
    offerId: offer!.offerId,
  });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });

  await invoke(page, "plugins_run", {
    request: { commandId: `${developerId}:develop`, query: "developer" },
  });
  const devtools = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((view) => view.url().includes(`${developerId}/dist/index.html`));
  await expect.poll(() => devtools().length).toBe(1);
  const tool = devtools()[0]!;
  await expect(
    tool.getByRole("complementary").getByRole("button", { name: "新建项目" }),
  ).toBeVisible();

  // 保存位置只需是普通目录，工程会创建在 <保存位置>/<插件 ID> 下。
  const parent = join(native.root, "projects");
  await mkdir(parent);
  const project = join(parent, projectId);
  await tool.getByRole("complementary").getByRole("button", { name: "新建项目" }).click();
  await tool.getByLabel("名称").fill("HMR 演示");
  await tool.getByLabel("插件 ID").fill(projectId);
  await tool.getByRole("button", { name: "选择目录并创建" }).click();
  await execute(
    "powershell.exe",
    ["-NoProfile", "-File", folderSelector, String(native.pid), parent],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect(tool.getByRole("heading", { name: "HMR 演示" })).toBeVisible({ timeout: 20_000 });

  await execute("vp.exe", ["install"], {
    cwd: project,
    windowsHide: true,
    timeout: 180_000,
    env: installEnvironment,
  });
  await execute("vp.exe", ["run", "build"], {
    cwd: project,
    windowsHide: true,
    timeout: 120_000,
  });

  const server = spawn("vp.exe", ["dev", "--host", "127.0.0.1", "--port", "5188", "--strictPort"], {
    cwd: project,
    windowsHide: true,
    stdio: "pipe",
  });
  try {
    await waitPort(5188);
    await tool.getByRole("tab", { name: "开发指南" }).click();
    await tool.getByLabel("开发服务器").fill("http://127.0.0.1:5188");
    await tool.getByLabel("开发服务器").blur();
    await tool.getByRole("button", { name: "启动预览" }).click();
    await confirm(native.pid, "注册开发插件并授权");
    await expect(tool.getByText("预览中")).toBeVisible();
    await expect
      .poll(async () => {
        const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
        return plugins.find((plugin) => plugin.id === projectId)?.development?.origin;
      })
      .toBe("http://127.0.0.1:5188");
    const commands = await invoke<Array<{ id: string; development?: boolean }>>(
      page,
      "plugins_commands",
    );
    expect(commands.find((command) => command.id === `${projectId}:open`)?.development).toBe(true);

    await invoke(page, "plugins_run", {
      request: { commandId: `${projectId}:open`, query: "HMR" },
    });
    const pluginPages = () =>
      native.browser
        .contexts()[0]!
        .pages()
        .filter((view) => view.url().startsWith("http://127.0.0.1:5188/"));
    await expect.poll(() => pluginPages().length).toBeGreaterThan(0);
    const pluginPage = pluginPages()[0]!;
    await expect(pluginPage.getByRole("heading", { name: "HMR 演示" })).toBeVisible();

    const appVue = join(project, "src/App.vue");
    await writeFile(
      appVue,
      (await readFile(appVue, "utf8")).replace(
        '<h1 class="truncate text-base font-semibold">HMR 演示</h1>',
        '<h1 class="truncate text-base font-semibold">HMR 生效</h1>',
      ),
    );
    await expect(pluginPage.getByRole("heading", { name: "HMR 生效" })).toBeVisible({
      timeout: 20_000,
    });

    await invoke(page, "plugins_run", {
      request: { commandId: `${developerId}:develop`, query: "developer" },
    });
    const tool2 = devtools()[0]!;
    await tool2.getByRole("tab", { name: "开发指南" }).click();
    await tool2.getByRole("button", { name: "停止预览" }).click();
    await expect
      .poll(async () => {
        const plugins = await invoke<PluginSummary[]>(page, "plugins_list");
        return plugins.some((plugin) => plugin.id === projectId);
      })
      .toBe(false);
  } finally {
    await execute("taskkill.exe", ["/PID", String(server.pid), "/T", "/F"], {
      windowsHide: true,
    }).catch(() => undefined);
  }
});
