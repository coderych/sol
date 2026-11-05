import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test as base, expect, chromium, type Browser, type Page } from "@playwright/test";
import {
  DEFAULT_SETTINGS,
  type AppInfo,
  type HostSettingsSnapshot,
  type SolSettings,
} from "@sol/core";

export interface NativeSession {
  page: Page;
  browser: Browser;
  root: string;
  files: string;
  marker: string;
  restart: () => Promise<Page>;
}

export function powershell(command: string): string {
  return execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      `[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); ${command}`,
    ],
    {
      windowsHide: true,
      encoding: "utf8",
      timeout: 15_000,
    },
  ).trim();
}

export async function invoke<T>(
  page: Page,
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  // 直接使用真实 WebView2 的 IPC；原生测试不安装 browser-host。
  const result = await page.evaluate(
    async ({ command, args }) => {
      try {
        return {
          ok: true as const,
          value: await window.__TAURI_INTERNALS__.invoke<T>(command, args),
        };
      } catch (error) {
        return { ok: false as const, error };
      }
    },
    {
      command,
      args,
    },
  );
  if (!result.ok) throw result.error;
  return result.value;
}

export async function nativeSettings(page: Page): Promise<HostSettingsSnapshot> {
  return invoke(page, "settings_get");
}

async function freePort(): Promise<number> {
  const server = createServer();
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("无法分配 WebView2 调试端口");
  const port = address.port;
  await new Promise<void>((resolve, reject) =>
    server.close((error) => (error ? reject(error) : resolve())),
  );
  return port;
}

export const test = base.extend<{ native: NativeSession; preserveClipboard: boolean }>({
  preserveClipboard: [false, { option: true }],
  native: async ({ preserveClipboard }, use, testInfo) => {
    if (process.platform !== "win32")
      throw new Error("原生 e2e 需要 Windows 和 WebView2；浏览器测试使用 vp run test:e2e。");
    const executable = fileURLToPath(
      new URL("../../../apps/desktop/src-tauri/target/e2e/app.exe", import.meta.url),
    );
    const root = await mkdtemp(join(tmpdir(), "sol-e2e-"));
    const files = join(root, "files");
    const appData = join(root, "roaming");
    const programs = join(appData, "Microsoft", "Windows", "Start Menu", "Programs");
    const helper = join(files, "SolE2EProbe.exe");
    const marker = join(files, "launched.marker");
    let child: ChildProcess | undefined;
    let browser: Browser | undefined;
    let clipboardGuard: ChildProcess | undefined;
    let logs = "";
    const errors: string[] = [];

    async function stop(): Promise<void> {
      if (browser) await browser.close().catch(() => undefined);
      browser = undefined;
      if (child?.pid && child.exitCode === null) {
        execFileSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], {
          windowsHide: true,
          stdio: "ignore",
        });
      }
      child = undefined;
    }

    async function start(): Promise<Page> {
      const port = await freePort();
      child = spawn(executable, [], {
        cwd: root,
        windowsHide: true,
        env: {
          ...process.env,
          SOL_E2E_DATA_DIR: root,
          APPDATA: appData,
          ProgramData: join(root, "program-data"),
          WEBVIEW2_USER_DATA_FOLDER: join(root, "webview"),
          WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`,
        },
        stdio: ["ignore", "pipe", "pipe"],
      });
      child.stdout?.on("data", (data: Buffer) => {
        logs += data.toString();
      });
      child.stderr?.on("data", (data: Buffer) => {
        logs += data.toString();
      });
      let startupError: Error | undefined;
      child.on("error", (error) => {
        startupError = error;
      });
      await expect
        .poll(
          async () => {
            if (startupError) throw startupError;
            if (child?.exitCode !== null) throw new Error(`Sol 启动退出：${logs}`);
            try {
              browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, {
                timeout: 1000,
              });
              return true;
            } catch {
              return false;
            }
          },
          { timeout: 40_000, intervals: [200, 500, 1000], message: "连接真实 Sol WebView2" },
        )
        .toBe(true);
      const context = browser!.contexts()[0]!;
      context.on("page", (page) => page.on("pageerror", (error) => errors.push(error.message)));
      await expect.poll(() => context.pages().length).toBeGreaterThan(0);
      const page = context.pages()[0]!;
      page.on("pageerror", (error) => errors.push(error.message));
      await page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke));
      const info = await invoke<AppInfo>(page, "app_info");
      expect(resolve(info.configDir), "必须在独立测试目录运行，禁止写入用户配置").toBe(
        resolve(root),
      );
      await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
      return page;
    }

    try {
      await mkdir(programs, { recursive: true });
      await mkdir(files, { recursive: true });
      await mkdir(join(root, "program-data"), { recursive: true });
      await writeFile(join(files, "项目计划.txt"), "Sol native e2e fixture\n");
      await mkdir(join(files, "项目资料"));
      await mkdir(join(files, "node_modules"));
      await writeFile(join(files, "node_modules", "必须忽略.txt"), "ignored");
      const setup = join(root, "setup.ps1");
      await writeFile(
        setup,
        `param([string]$HelperPath, [string]$ShortcutPath)
Add-Type -TypeDefinition 'using System; using System.IO; public class SolE2EProbe { public static void Main() { File.WriteAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "launched.marker"), "launched"); } }' -OutputAssembly $HelperPath -OutputType WindowsApplication
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($ShortcutPath)
$shortcut.TargetPath = $HelperPath
$shortcut.WorkingDirectory = Split-Path -Parent $HelperPath
$shortcut.Save()
`,
      );
      execFileSync(
        "powershell.exe",
        [
          "-NoProfile",
          "-NonInteractive",
          "-File",
          setup,
          helper,
          join(programs, "Sol E2E Probe.lnk"),
        ],
        { windowsHide: true, timeout: 15_000 },
      );
      // 保持现有开机自启注册状态，测试不会切换用户的 Run 注册表项。
      const autostart =
        powershell(
          "$key = Get-Item 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -ErrorAction SilentlyContinue; if ($key) { [bool]$key.GetValue('Sol') } else { $false }",
        ) === "True";
      const settings: SolSettings = {
        ...DEFAULT_SETTINGS,
        autostart,
        hotkey: "Ctrl+Alt+Shift+F11",
        quickActions: [],
        autoPasteSeconds: 0,
        animationsEnabled: false,
        blurPolicy: "never",
        clearSearchIdle: "never",
        fileSearchDirectories: [files],
      };
      await writeFile(
        join(root, "settings.json"),
        JSON.stringify({ schemaVersion: 4, revision: 1, values: settings }),
      );
      if (preserveClipboard) {
        const guard = join(root, "clipboard-guard.ps1");
        await writeFile(
          guard,
          `param([string]$Directory)
Add-Type -AssemblyName System.Windows.Forms
$data = [System.Windows.Forms.Clipboard]::GetDataObject()
$original = New-Object System.Windows.Forms.DataObject
if ($data) {
  foreach ($format in $data.GetFormats($false)) { $original.SetData($format, $false, $data.GetData($format, $false)) }
}
[System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-ready'), 'ready')
while (!(Test-Path -LiteralPath (Join-Path $Directory 'clipboard-restore'))) { Start-Sleep -Milliseconds 100 }
if ($data) { [System.Windows.Forms.Clipboard]::SetDataObject($original, $true) } else { [System.Windows.Forms.Clipboard]::Clear() }
`,
        );
        clipboardGuard = spawn(
          "powershell.exe",
          ["-STA", "-NoProfile", "-NonInteractive", "-File", guard, root],
          { windowsHide: true, stdio: "pipe" },
        );
        clipboardGuard.stderr?.on("data", (data: Buffer) => {
          logs += data.toString();
        });
        await expect
          .poll(() => readFile(join(root, "clipboard-ready"), "utf8").catch(() => null))
          .toBe("ready");
      }
      const page = await start();
      await use({
        page,
        browser: browser!,
        root,
        files,
        marker,
        restart: async () => {
          await stop();
          return start();
        },
      });
      expect(errors, "真实 WebView 不应产生未处理异常").toEqual([]);
    } finally {
      if (testInfo.status !== testInfo.expectedStatus) {
        await testInfo.attach("native-host.log", { body: logs, contentType: "text/plain" });
        const page = browser?.contexts()[0]?.pages()[0];
        if (page)
          await testInfo.attach("native-page", {
            body: await page.screenshot().catch(() => Buffer.from([])),
            contentType: "image/png",
          });
      }
      await stop();
      if (clipboardGuard) {
        const exited = once(clipboardGuard, "exit");
        await writeFile(join(root, "clipboard-restore"), "restore");
        await exited;
        expect(clipboardGuard.exitCode, "恢复原有系统剪贴板").toBe(0);
      }
      expect(dirname(root), "只清理系统临时目录中的测试数据").toBe(resolve(tmpdir()));
      expect(basename(root), "只清理 e2e 创建的目录").toMatch(/^sol-e2e-/);
      await rm(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
    }
  },
  page: async ({ native }, use) => {
    await use(native.page);
  },
});

export async function persistedSettings(
  root: string,
): Promise<{ revision: number; values: SolSettings }> {
  return JSON.parse(await readFile(join(root, "settings.json"), "utf8"));
}

export { expect };
