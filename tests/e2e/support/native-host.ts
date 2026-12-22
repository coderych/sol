import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import {
  access,
  copyFile,
  mkdtemp,
  mkdir,
  readFile,
  realpath,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test as base, expect, chromium, type Browser, type Page } from "@playwright/test";
import {
  DEFAULT_SETTINGS,
  type AppInfo,
  type HostSettingsSnapshot,
  type PluginMarketSnapshot,
  type PluginSummary,
  type SolSettings,
} from "@sol/core";

export interface NativeSession {
  readonly pid: number;
  page: Page;
  browser: Browser;
  root: string;
  files: string;
  marker: string;
  restart: () => Promise<Page>;
  terminate: () => Promise<void>;
}

const PROBE_SOURCE =
  'using System; using System.IO; public class SolE2EProbe { public static void Main() { File.WriteAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "launched.marker"), "launched"); } }';
const PROBE_HASH = createHash("sha256").update(PROBE_SOURCE).digest("hex").slice(0, 16);
const PROBE_CACHE_DIR = join(tmpdir(), "sol-e2e-probe-cache");
const PROBE_CACHE_EXE = join(PROBE_CACHE_DIR, `SolE2EProbe-${PROBE_HASH}.exe`);

async function ensureProbeExecutable(): Promise<string> {
  const exists = await access(PROBE_CACHE_EXE).then(
    () => true,
    () => false,
  );
  if (exists) return PROBE_CACHE_EXE;
  await mkdir(PROBE_CACHE_DIR, { recursive: true });
  const tempExe = join(
    PROBE_CACHE_DIR,
    `SolE2EProbe-${PROBE_HASH}-${process.pid}-${Date.now()}.exe`,
  );
  const compileScript = join(
    PROBE_CACHE_DIR,
    `compile-${PROBE_HASH}-${process.pid}-${Date.now()}.ps1`,
  );
  try {
    await writeFile(
      compileScript,
      `param([string]$OutputPath)
Add-Type -TypeDefinition '${PROBE_SOURCE}' -OutputAssembly $OutputPath -OutputType WindowsApplication
`,
    );
    execFileSync(
      "powershell.exe",
      ["-NoProfile", "-NonInteractive", "-File", compileScript, tempExe],
      { windowsHide: true, timeout: 15_000 },
    );
    try {
      await rename(tempExe, PROBE_CACHE_EXE);
    } catch {
      const raced = await access(PROBE_CACHE_EXE).then(
        () => true,
        () => false,
      );
      if (!raced) throw new Error("无法写入缓存的 SolE2EProbe.exe");
    }
  } finally {
    await rm(compileScript, { force: true }).catch(() => undefined);
    await rm(tempExe, { force: true }).catch(() => undefined);
  }
  return PROBE_CACHE_EXE;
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

let configurationLockSequence = 0;
export async function lockConfiguration(root: string, file: string): Promise<() => Promise<void>> {
  const directory = join(root, `configuration-lock-${++configurationLockSequence}`);
  await mkdir(directory);
  const helper = fileURLToPath(new URL("../../fixtures/config-lock.ps1", import.meta.url));
  const child = spawn(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", helper, directory, file],
    { windowsHide: true, stdio: "pipe" },
  );
  const exited = once(child, "exit");
  const release = async () => {
    await writeFile(join(directory, "config-unlock"), "unlock");
    await exited;
    expect(child.exitCode, "配置占用测试进程正常退出").toBe(0);
  };
  try {
    await expect
      .poll(() => readFile(join(directory, "config-locked"), "utf8").catch(() => null))
      .toBe("ready");
    return release;
  } catch (error) {
    await release();
    throw error;
  }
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

export async function ensureOfficialPlugins(page: Page, ids = ["com.sol.sdk-demo"]): Promise<void> {
  const installed = await invoke<PluginSummary[]>(page, "plugins_list");
  const missing = ids.filter((id) => !installed.some((plugin) => plugin.id === id));
  if (!missing.length) return;
  const market = await invoke<PluginMarketSnapshot>(page, "plugins_market", { refresh: true });
  for (const id of missing) {
    const offer = market.plugins.find((plugin) => plugin.id === id)?.offers[0];
    if (!offer) throw new Error(`官方市场缺少 ${id}，请先运行 vp run market:package`);
    const draft = await invoke<{ token: string; permissions: string[] }>(
      page,
      "plugins_market_prepare",
      { offerId: offer.offerId },
    );
    await invoke(page, "plugins_install", {
      token: draft.token,
      permissions: draft.permissions,
    });
  }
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

export const test = base.extend<
  { native: NativeSession; preserveClipboard: boolean; workspaceOrigin: string | undefined },
  { desktopAwake: void }
>({
  desktopAwake: [
    // eslint-disable-next-line no-empty-pattern -- Playwright requires destructuring fixture parameters.
    async ({}, use) => {
      if (process.platform !== "win32") {
        await use();
        return;
      }
      const directory = await mkdtemp(join(tmpdir(), "sol-e2e-awake-"));
      const helper = fileURLToPath(new URL("../../fixtures/desktop-awake.ps1", import.meta.url));
      const child = spawn(
        "powershell.exe",
        ["-NoProfile", "-NonInteractive", "-File", helper, directory, String(process.pid)],
        { windowsHide: true, stdio: "pipe" },
      );
      const exited = once(child, "exit");
      try {
        await expect
          .poll(() => {
            if (child.exitCode !== null)
              throw new Error(`桌面活动租约进程已退出：${child.exitCode}`);
            return readFile(join(directory, "desktop-awake-ready"), "utf8").catch(() => null);
          })
          .toBe("ready");
        await use();
      } finally {
        await writeFile(join(directory, "desktop-awake-stop"), "stop").catch(() => undefined);
        await Promise.race([exited, new Promise<void>((resolve) => setTimeout(resolve, 3000))]);
        if (child.exitCode === null && child.signalCode === null) {
          child.kill();
          await Promise.race([exited, new Promise<void>((resolve) => setTimeout(resolve, 3000))]);
        }
        await rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
      }
    },
    { scope: "worker", auto: true },
  ],
  preserveClipboard: [false, { option: true }],
  workspaceOrigin: [undefined, { option: true }],
  native: async ({ preserveClipboard, workspaceOrigin }, use, testInfo) => {
    if (process.platform !== "win32")
      throw new Error("原生 e2e 需要 Windows 和 WebView2；浏览器测试使用 vp run test:e2e。");
    const executable = fileURLToPath(
      new URL("../../../apps/desktop/src-tauri/target/e2e/app.exe", import.meta.url),
    );
    const temporaryDirectory = await realpath(tmpdir());
    const root = await mkdtemp(join(temporaryDirectory, "sol-e2e-"));
    const files = join(root, "files");
    const appData = join(root, "roaming");
    const programs = join(appData, "Microsoft", "Windows", "Start Menu", "Programs");
    const helper = join(files, "SolE2EProbe.exe");
    const marker = join(files, "launched.marker");
    let child: ChildProcess | undefined;
    let browser: Browser | undefined;
    let activeHostPage: Page | undefined;
    let clipboardGuard: ChildProcess | undefined;
    let clipboardExited: Promise<unknown[]> | undefined;
    let clipboardPreserved = false;
    let logs = "";
    const errors: string[] = [];

    async function stop(): Promise<void> {
      if (child?.pid && child.exitCode === null && child.signalCode === null) {
        const exited = once(child, "exit");
        let failure: unknown;
        try {
          execFileSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], {
            windowsHide: true,
            stdio: "ignore",
          });
        } catch (error) {
          failure = error;
        }
        // WebView 子进程可能先结束，使 /T 返回非零；以本次 spawn 的退出事件确认宿主已终止。
        await new Promise<void>((resolve, reject) => {
          const timer = setTimeout(() => reject(failure ?? new Error("测试宿主未退出")), 5000);
          exited.then(
            () => {
              clearTimeout(timer);
              resolve();
            },
            (error) => {
              clearTimeout(timer);
              reject(error);
            },
          );
        });
      }
      if (browser) await browser.close().catch(() => undefined);
      activeHostPage = undefined;
      browser = undefined;
      child = undefined;
    }

    async function start(): Promise<Page> {
      const port = await freePort();
      child = spawn(executable, [], {
        cwd: root,
        windowsHide: true,
        env: {
          ...process.env,
          ...(workspaceOrigin && {
            SOL_SUPABASE_URL: workspaceOrigin,
            SOL_SUPABASE_PUBLISHABLE_KEY: "sb_publishable_e2e",
          }),
          SOL_E2E_DATA_DIR: root,
          NO_PROXY: "127.0.0.1,localhost,::1",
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
                noDefaults: true,
                timeout: 5000,
              });
              return "connected";
            } catch (error) {
              return error instanceof Error ? error.message : String(error);
            }
          },
          { timeout: 40_000, intervals: [200, 500, 1000], message: "连接真实 Sol WebView2" },
        )
        .toBe("connected");
      const context = browser!.contexts()[0]!;
      context.on("page", (page) => page.on("pageerror", (error) => errors.push(error.message)));
      await expect.poll(() => context.pages().length).toBeGreaterThan(0);
      let hostPage: Page | undefined;
      await expect
        .poll(
          async () => {
            for (const candidate of context.pages()) {
              const main = await candidate
                .evaluate(
                  () =>
                    (
                      globalThis as unknown as {
                        __TAURI_INTERNALS__?: { metadata?: { currentWebview?: { label: string } } };
                      }
                    ).__TAURI_INTERNALS__?.metadata?.currentWebview?.label === "main",
                )
                .catch(() => false);
              if (main) {
                hostPage = candidate;
                return true;
              }
            }
            return false;
          },
          { message: "选择主宿主 WebView，排除启动预创建的页面" },
        )
        .toBe(true);
      const page = hostPage!;
      activeHostPage = page;
      page.on("pageerror", (error) => errors.push(error.message));
      await page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke));
      const info = await invoke<AppInfo>(page, "app_info");
      expect(resolve(info.configDir), "必须在独立测试目录运行，禁止写入用户配置").toBe(
        resolve(root),
      );
      await expect(page.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
      await ensureOfficialPlugins(page);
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
      const cachedProbe = await ensureProbeExecutable();
      await copyFile(cachedProbe, helper);
      const setup = join(root, "setup.ps1");
      await writeFile(
        setup,
        `param([string]$HelperPath, [string]$ShortcutPath)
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
        // 宿主设置文档保留 schemaVersion（插件契约硬切不影响宿主数据迁移链）。
        JSON.stringify({ schemaVersion: 1, revision: 1, values: settings }),
      );
      if (preserveClipboard) {
        const guard = join(root, "clipboard-guard.ps1");
        await writeFile(
          guard,
          `param([string]$Directory)
$ErrorActionPreference = 'Stop'
try {
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class SolClipboardSequence { [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber(); }'
for ($attempt = 0; $attempt -lt 30; $attempt++) {
  if (Test-Path -LiteralPath (Join-Path $Directory 'clipboard-restore')) { exit 1 }
  try {
    $stage = 'data-object'
    $sequence = [SolClipboardSequence]::GetClipboardSequenceNumber()
    $data = [System.Windows.Forms.Clipboard]::GetDataObject()
    $original = New-Object System.Windows.Forms.DataObject
    if ($data) {
      $stage = 'format-list'
      $formats = $data.GetFormats($false)
      $index = 0
      foreach ($format in $formats) {
        $stage = "format-data-$index"
        $value = $data.GetData($format, $false)
        $stage = "format-copy-$index"
        $original.SetData($format, $false, $value)
        $index++
      }
    }
    $stage = 'sequence-check'
    if ($sequence -ne [SolClipboardSequence]::GetClipboardSequenceNumber()) { throw 'System clipboard changed while being preserved' }
    break
  } catch {
    $cause = $_.Exception
    while ($cause.InnerException) { $cause = $cause.InnerException }
    [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-preserve-status'), "stage=$stage; attempt=$attempt; hresult=$($cause.HResult)")
    if ($attempt -eq 29) { throw }
    Start-Sleep -Milliseconds 100
  }
}
[System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-ready'), 'ready')
while (!(Test-Path -LiteralPath (Join-Path $Directory 'clipboard-restore'))) { Start-Sleep -Milliseconds 100 }
$restoreDeadline = [DateTime]::UtcNow.AddSeconds(5)
$restored = $false
while ([DateTime]::UtcNow -lt $restoreDeadline) {
  try {
    foreach ($format in $original.GetFormats($false)) {
      $value = $original.GetData($format, $false)
      if ($value -is [System.IO.Stream] -and $value.CanSeek) { $value.Position = 0 }
    }
    if ($data) { [System.Windows.Forms.Clipboard]::SetDataObject($original, $true, 30, 100) } else { [System.Windows.Forms.Clipboard]::Clear() }
    [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-restored'), 'restored')
    $restored = $true
    break
  } catch {
    [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-restore-error'), 'System clipboard restore is waiting for access')
    Start-Sleep -Milliseconds 250
  }
}
if (-not $restored) {
  [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-restore-error'), 'System clipboard restore timed out')
  exit 1
}
} catch {
  [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-error'), 'System clipboard cannot be preserved')
  exit 1
}
`,
        );
        clipboardGuard = spawn(
          "powershell.exe",
          ["-STA", "-NoProfile", "-NonInteractive", "-File", guard, root],
          { windowsHide: true, stdio: "pipe" },
        );
        clipboardExited = once(clipboardGuard, "exit");
        clipboardGuard.stderr?.on("data", (data: Buffer) => {
          logs += data.toString();
        });
        try {
          await expect
            .poll(async () => {
              const error = await readFile(join(root, "clipboard-error"), "utf8").catch(() => null);
              if (error) throw new Error(error);
              return readFile(join(root, "clipboard-ready"), "utf8").catch(() => null);
            })
            .toBe("ready");
        } catch (cause) {
          const status = await readFile(join(root, "clipboard-preserve-status"), "utf8").catch(
            () => "unknown stage",
          );
          throw new Error(`System clipboard cannot be preserved: ${status}`, { cause });
        }
        clipboardPreserved = true;
      }
      const page = await start();
      await use({
        get pid() {
          return child!.pid!;
        },
        page,
        get browser() {
          return browser!;
        },
        root,
        files,
        marker,
        terminate: async () => {
          expect(child?.exitCode, "中断前测试宿主必须仍在运行").toBeNull();
          expect(child?.signalCode, "中断前测试宿主不能已被终止").toBeNull();
          await stop();
        },
        restart: async () => {
          await stop();
          return start();
        },
      });
      expect(errors, "真实 WebView 不应产生未处理异常").toEqual([]);
    } finally {
      if (testInfo.status !== testInfo.expectedStatus) {
        await testInfo.attach("native-host.log", { body: logs, contentType: "text/plain" });
        const page =
          (activeHostPage && !activeHostPage.isClosed() ? activeHostPage : undefined) ??
          browser?.contexts()[0]?.pages()[0];
        if (page)
          await testInfo.attach("native-page", {
            body: await page.screenshot().catch(() => Buffer.from([])),
            contentType: "image/png",
          });
      }
      await stop();
      if (clipboardGuard) {
        await writeFile(join(root, "clipboard-restore"), "restore").catch(() => undefined);
        await Promise.race([
          clipboardExited,
          new Promise<void>((resolve) => setTimeout(resolve, 8000)),
        ]);
        if (clipboardGuard.exitCode === null && clipboardGuard.signalCode === null) {
          clipboardGuard.kill();
          await Promise.race([
            clipboardExited,
            new Promise<void>((resolve) => setTimeout(resolve, 2000)),
          ]);
        }
        if (clipboardPreserved) expect(clipboardGuard.exitCode, "恢复原有系统剪贴板").toBe(0);
      }
      expect(dirname(root), "只清理系统临时目录中的测试数据").toBe(temporaryDirectory);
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
