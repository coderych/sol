import { copyFile, readFile, rm, stat, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import type { AppIndexSnapshot, FileIndexSnapshot, PinnedEntry, UsageRecord } from "@sol/core";
import {
  test,
  expect,
  invoke,
  nativeSettings,
  persistedSettings,
  powershell,
} from "../support/native-host";
import { openSettings, searchInput, searchResults, selectSetting, settingRow } from "../support/ui";

test("真实宿主扫描快捷方式和文件，排除 node_modules", async ({ page, native }) => {
  await expect
    .poll(async () => (await invoke<AppIndexSnapshot>(page, "apps_list")).indexing)
    .toBe(false);
  await searchInput(page).fill("Sol E2E Probe");
  await expect(
    searchResults(page).getByRole("option", { name: "Sol E2E Probe" }).first(),
  ).toBeVisible();
  await expect
    .poll(async () => (await invoke<FileIndexSnapshot>(page, "files_state")).indexing)
    .toBe(false);
  await searchInput(page).fill("项目计划");
  await expect(
    searchResults(page).getByRole("option", { name: "项目计划.txt" }).first(),
  ).toBeVisible();
  await searchInput(page).fill("项目资料");
  await expect(searchResults(page).getByRole("option", { name: "项目资料" }).first()).toBeVisible();
  await searchInput(page).fill("必须忽略");
  await expect(searchResults(page).getByRole("option", { name: /复制文本/ })).toBeVisible();
  await expect(searchResults(page).getByRole("option", { name: /必须忽略/ })).toHaveCount(0);
  expect((await invoke<FileIndexSnapshot>(page, "files_state")).roots).toEqual([native.files]);
});

test("从搜索启动真实应用，系统执行标记和 SQLite 使用记录一致", async ({ page, native }) => {
  await searchInput(page).fill("Sol E2E Probe");
  await searchResults(page).getByRole("option", { name: "Sol E2E Probe" }).first().click();
  await expect.poll(() => readFile(native.marker, "utf8").catch(() => null)).toBe("launched");
  await expect
    .poll(async () =>
      (await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 })).some(
        (record) => record.title === "Sol E2E Probe",
      ),
    )
    .toBe(true);
  await expect(searchInput(page)).toHaveValue("");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await invoke(page, "window_show");
  await expect(
    searchResults(page)
      .getByRole("group", { name: "最近使用", exact: true })
      .getByRole("option", { name: "Sol E2E Probe" }),
  ).toBeVisible();
  const retained = await searchResults(page)
    .getByRole("group", { name: "最近使用", exact: true })
    .getByRole("option", { name: "Sol E2E Probe" })
    .evaluate(async (row) => {
      const results = document.getElementById("sol-search-results")!;
      const height = results.style.height;
      let removed = false;
      let heightChanged = false;
      const observer = new MutationObserver((records) => {
        removed ||= records.some((record) =>
          [...record.removedNodes].some((node) => node.contains(row)),
        );
        heightChanged ||= results.style.height !== height;
      });
      observer.observe(results, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["style"],
      });
      await window.__TAURI_INTERNALS__.invoke("window_hide");
      await window.__TAURI_INTERNALS__.invoke("window_show");
      await new Promise((resolve) => setTimeout(resolve, 400));
      observer.disconnect();
      return { removed, heightChanged, connected: row.isConnected };
    });
  expect(retained).toEqual({ removed: false, heightChanged: false, connected: true });
});

test("真实文件打开执行测试程序并记录文件使用历史", async ({ page, native }) => {
  await selectNativeListMode(page);
  await searchInput(page).fill("SolE2EProbe.exe");
  await searchResults(page)
    .getByRole("option", { name: /^SolE2EProbe\.exe / })
    .click();
  await expect.poll(() => readFile(native.marker, "utf8").catch(() => null)).toBe("launched");
  await expect
    .poll(async () =>
      (await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 })).some(
        (record) =>
          record.kind === "file" && record.target === join(native.files, "SolE2EProbe.exe"),
      ),
    )
    .toBe(true);
});

test("新安装的桌面端可直接打开账号登录", async ({ page }) => {
  await openSettings(page);
  await expect(page.getByLabel("密码", { exact: true })).toHaveCount(0);
  const originalSection = page
    .getByRole("navigation")
    .getByRole("button", { name: "常规", exact: true });
  await expect(originalSection).toHaveAttribute("aria-current", "page");
  const entry = page.getByRole("button", { name: "登录", exact: true });
  await entry.click();
  const dialog = page.getByRole("dialog", { name: "登录 Sol 账号" });
  await expect(dialog.getByRole("button", { name: "使用 GitHub 登录" })).toBeFocused();
  await expect(dialog.getByLabel("邮箱", { exact: true })).toBeVisible();
  await dialog.screenshot({ path: test.info().outputPath("account-login.png"), scale: "css" });
  await dialog.getByRole("button", { name: "创建账号" }).click();
  const signup = page.getByRole("dialog", { name: "创建 Sol 账号" });
  await expect(signup.getByLabel("密码", { exact: true })).toHaveAttribute(
    "autocomplete",
    "new-password",
  );
  await expect(signup.getByRole("button", { name: "使用 GitHub 登录" })).toBeVisible();
  await signup.getByRole("button", { name: "登录", exact: true }).click();
  await dialog.getByLabel("密码", { exact: true }).fill("not-a-real-password");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByLabel("密码", { exact: true })).toHaveCount(0);
  await expect(originalSection).toHaveAttribute("aria-current", "page");
  await expect(entry).toBeFocused();
  await entry.press("Enter");
  await expect(dialog.getByLabel("密码", { exact: true })).toHaveValue("");
});

test("修改主题和提示写入真实配置，重启后保留", async ({ page, native }) => {
  await openSettings(page);
  await selectSetting(page, "主题", "深色");
  await settingRow(page, "搜索提示文字").getByRole("textbox").fill("原生持久化测试");
  await expect
    .poll(async () => (await persistedSettings(native.root)).values.placeholder)
    .toBe("原生持久化测试");
  expect((await persistedSettings(native.root)).values.theme).toBe("dark");
  const restarted = await native.restart();
  await expect(searchInput(restarted)).toHaveAttribute("placeholder", "原生持久化测试");
  await expect(restarted.locator("html")).toHaveClass(/dark/);
});

test("固定结果保存到 SQLite，重启后可取消固定", async ({ page, native }) => {
  await searchInput(page).fill("Sol E2E Probe");
  await searchResults(page)
    .getByRole("option", { name: "Sol E2E Probe" })
    .first()
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "固定到搜索框", exact: true }).click();
  await expect.poll(async () => (await invoke<PinnedEntry[]>(page, "pinned_list")).length).toBe(1);
  const restarted = await native.restart();
  const pinned = searchResults(restarted).getByRole("group", { name: "固定", exact: true });
  await expect(pinned.getByRole("option", { name: "Sol E2E Probe" })).toBeVisible();
  await pinned.getByRole("option").click({ button: "right" });
  await restarted.getByRole("menuitem", { name: "从固定分组移除", exact: true }).click();
  await expect
    .poll(async () => (await invoke<PinnedEntry[]>(restarted, "pinned_list")).length)
    .toBe(0);
});

test("真实全局快捷键可从系统唤起隐藏窗口", async ({ page }) => {
  expect((await nativeSettings(page)).hotkey.registered).toBe(true);
  await invoke(page, "window_hide");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  powershell("$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F11}')");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect(searchInput(page)).toBeFocused();
});

test("快捷中心录制的真实组合键唤起窗口并带入查询", async ({ page }) => {
  await openSettings(page);
  await page
    .getByRole("navigation", { name: "设置", exact: true })
    .getByRole("button", { name: "快捷键", exact: true })
    .click();
  await page.getByRole("button", { name: "添加快捷动作", exact: true }).click();
  await expect.poll(async () => (await nativeSettings(page)).value.quickActions.length).toBe(1);
  const record = page.getByRole("button", { name: "录制主唤起快捷键", exact: true }).last();
  await record.click();
  await expect(record).toContainText("请按下组合键");
  await record.press("Control+Alt+Shift+F10");
  await expect
    .poll(async () => (await nativeSettings(page)).value.quickActions[0]?.accelerator)
    .toBe("Ctrl+Alt+Shift+F10");
  await page.getByRole("combobox", { name: "搜索应用、文件、目录或命令", exact: true }).click();
  await page.getByRole("listbox").getByRole("option", { name: "带入搜索内容" }).click();
  await page.getByPlaceholder("搜索内容", { exact: true }).fill("Sol E2E Probe");
  await expect
    .poll(async () => (await nativeSettings(page)).value.quickActions[0]?.query)
    .toBe("Sol E2E Probe");
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
  await invoke(page, "window_hide");
  powershell("$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F10}')");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect(searchInput(page)).toHaveValue("Sol E2E Probe");
  await expect(
    searchResults(page).getByRole("option", { name: "Sol E2E Probe" }).first(),
  ).toBeVisible();
});

test("设置分离为真实窗口，编辑同步到主窗口并可收回", async ({ page, native }) => {
  await openSettings(page);
  const context = native.browser.contexts()[0]!;
  const newPage = context.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const detached = await newPage;
  await expect(detached.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await settingRow(detached, "搜索提示文字").getByRole("textbox").fill("独立窗口同步");
  await expect
    .poll(async () => (await nativeSettings(page)).value.placeholder)
    .toBe("独立窗口同步");
  await expect(searchInput(page)).toHaveAttribute("placeholder", "独立窗口同步");
  await detached.getByRole("button", { name: "取消分离", exact: true }).click();
  await expect(page.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect(settingRow(page, "搜索提示文字").getByRole("textbox")).toHaveValue("独立窗口同步");
});

test("主窗口反复失焦、调整尺寸与唤起后宿主保持响应", async ({ page }) => {
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...snapshot.value, blurPolicy: "always" },
      expectedRevision: snapshot.revision,
    },
  });
  for (let round = 0; round < 30; round++) {
    await Promise.all([
      invoke(page, "window_set_size", { width: 720, height: round % 2 ? 58 : 450, search: true }),
      invoke(page, "window_hide"),
      nativeSettings(page),
    ]);
    await invoke(page, "window_show");
    await invoke(page, "window_search_geometry");
  }
  await expect(searchInput(page)).toBeVisible();
  expect((await nativeSettings(page)).value.blurPolicy).toBe("always");
});

test("空闲清空查询与五分钟自动扫描后宿主保持响应", async ({ page, native }) => {
  test.setTimeout(360_000);
  await expect
    .poll(async () => (await invoke<AppIndexSnapshot>(page, "apps_list")).indexing)
    .toBe(false);
  const before = await invoke<AppIndexSnapshot>(page, "apps_list");
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...snapshot.value, clearSearchIdle: "1m", animationsEnabled: true },
      expectedRevision: snapshot.revision,
    },
  });
  await searchInput(page).fill("Sol E2E Probe");
  await expect(
    searchResults(page).getByRole("option", { name: "Sol E2E Probe" }).first(),
  ).toBeVisible();
  const logFile = join(native.root, "logs", "sol.log");
  const completedScans = async () =>
    (await readFile(logFile, "utf8")).match(/应用索引完成：/g)?.length ?? 0;
  const scans = await completedScans();
  // 等待日志中的真实兜底扫描，期间不向 WebView 或原生消息泵发送探测请求。
  await expect.poll(completedScans, { timeout: 315_000, intervals: [1000] }).toBeGreaterThan(scans);
  await expect(searchInput(page)).toHaveValue("");
  expect((await invoke<AppIndexSnapshot>(page, "apps_list")).revision).toBeGreaterThan(
    before.revision,
  );
  expect((await nativeSettings(page)).value.clearSearchIdle).toBe("1m");
  await invoke(page, "window_search_geometry");
});

test("隐藏设置后空闲返回搜索，宿主可再次唤起", async ({ page }) => {
  test.setTimeout(90_000);
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...snapshot.value, returnToSearch: "30s" },
      expectedRevision: snapshot.revision,
    },
  });
  await openSettings(page);
  await invoke(page, "window_hide");
  await expect(searchInput(page)).toBeVisible({ timeout: 45_000 });
  await invoke(page, "window_show");
  await expect(searchInput(page)).toBeFocused();
  expect((await nativeSettings(page)).value.returnToSearch).toBe("30s");
});

test("关于页导出真实诊断文件", async ({ page }) => {
  await openSettings(page);
  await page
    .getByRole("navigation", { name: "设置", exact: true })
    .getByRole("button", { name: "关于", exact: true })
    .click();
  await page.getByRole("button", { name: "导出日志", exact: true }).click();
  const exported = page.getByText(/^已导出到 /);
  await expect(exported).toBeVisible();
  const path = await exported.getAttribute("title");
  expect(basename(path!)).toMatch(/^sol-diagnostics-\d+\.log$/);
  try {
    expect((await stat(path!)).size).toBeGreaterThan(0);
    expect(await readFile(path!, "utf8")).toContain("Sol 0.1.0");
  } finally {
    await rm(path!, { force: true });
  }
});

test("真实宿主拒绝扫描范围外的文件和旧 revision 保存", async ({ page, native }) => {
  const outside = join(native.root, "outside.txt");
  await writeFile(outside, "outside configured file roots");
  await expect(invoke(page, "files_open", { path: outside })).rejects.toMatchObject({
    code: "file_unavailable",
  });
  const snapshot = await nativeSettings(page);
  await expect(
    invoke(page, "settings_save", {
      request: { value: snapshot.value, expectedRevision: snapshot.revision - 1 },
    }),
  ).rejects.toMatchObject({ code: "settings_conflict" });
  expect((await persistedSettings(native.root)).revision).toBe(snapshot.revision);
});

test("绝对路径匹配内置打开操作，关闭文件索引后仍可打开带空格的显式路径", async ({
  page,
  native,
}) => {
  const target = join(native.root, "outside probe.exe");
  await copyFile(join(native.files, "SolE2EProbe.exe"), target);
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...snapshot.value, fileSearchEnabled: false },
      expectedRevision: snapshot.revision,
    },
  });
  await searchInput(page).fill(`"${target}"`);
  await searchResults(page).getByRole("option", { name: "打开文件或目录" }).first().click();
  await expect
    .poll(() => readFile(join(native.root, "launched.marker"), "utf8").catch(() => null))
    .toBe("launched");
});

test("系统设置支持搜索、固定和原生打开", async ({ page }) => {
  const before = powershell(
    "@(Get-Process SystemSettings -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) -join ','",
  );
  try {
    for (const [query, name] of [
      ["背景", "背景"],
      ["颜色", "颜色"],
      ["代理配置", "代理"],
    ]) {
      await searchInput(page).fill(query!);
      const result = searchResults(page).getByRole("option", { name: name! }).first();
      await expect(result).toBeVisible();
      await expect(result).not.toContainText("系统设置：");
      await expect
        .poll(() =>
          result
            .locator("img")
            .evaluateAll((images) =>
              images.some(
                (image) =>
                  image instanceof HTMLImageElement && image.complete && image.naturalWidth > 0,
              ),
            ),
        )
        .toBe(true);
    }
    const entry = {
      key: "command:sol:system:proxy",
      kind: "command",
      target: "sol:system:proxy",
      title: "代理",
      args: "",
    };
    await expect(
      invoke<PinnedEntry[]>(page, "pinned_set", { entry, pinned: true }),
    ).resolves.toEqual([entry]);
    await searchResults(page).getByRole("option", { name: "代理" }).first().click();
    await expect
      .poll(async () =>
        (await invoke<UsageRecord[]>(page, "usage_list", { limit: 80 })).some(
          (record) => record.target === "sol:system:proxy",
        ),
      )
      .toBe(true);
  } finally {
    const existing = before.split(",").filter(Boolean).map(Number);
    powershell(
      `Get-Process SystemSettings -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin @(${existing.join(",")}) } | ForEach-Object { [void]$_.CloseMainWindow() }`,
    );
  }
});

test.describe("系统剪贴板", () => {
  test.use({ preserveClipboard: true });

  test("内置复制路径使用真实文件句柄，拒绝已释放句柄", async ({ page, native }) => {
    const paths = [join(native.files, "项目计划.txt"), join(native.files, "项目资料")];
    const grants = await invoke<Array<{ token: string }>>(page, "paths_inspect", { paths });
    const pathTokens = grants.map((grant) => grant.token);
    await invoke(page, "commands_run", { commandId: "sol:copy-path", pathTokens });
    await expect
      .poll(() => powershell("Get-Clipboard -Raw").replace(/\r\n/g, "\n"))
      .toBe(paths.join("\n"));
    await invoke(page, "revoke_path_token", { token: pathTokens[0] });
    await expect(
      invoke(page, "commands_run", { commandId: "sol:copy-path", pathTokens }),
    ).rejects.toMatchObject({ code: "file_unavailable" });
  });

  test("真实剪贴板粘贴、复制路径和胶囊命令保持完整内容", async ({ page, native }) => {
    await invoke(page, "clipboard_write_text", { text: "Sol E2E Probe" });
    await searchInput(page).press("Control+v");
    await expect(searchInput(page)).toHaveValue("Sol E2E Probe");
    await searchResults(page)
      .getByRole("option", { name: "Sol E2E Probe" })
      .first()
      .click({ button: "right" });
    await page.getByRole("menuitem", { name: "复制路径", exact: true }).click();
    await expect
      .poll(() => powershell("Get-Clipboard -Raw"))
      .toBe(join(native.files, "SolE2EProbe.exe"));
    const text = "第一行原生内容\n第二行原生内容".repeat(3);
    await invoke(page, "clipboard_write_text", { text });
    await searchInput(page).press("Control+v");
    await expect(page.getByRole("button", { name: "转换为输入内容", exact: true })).toBeVisible();
    await searchResults(page).getByRole("option", { name: "复制文本" }).first().click();
    await expect.poll(() => powershell("Get-Clipboard -Raw")).toBe(text);
  });
});

async function selectNativeListMode(page: import("@playwright/test").Page): Promise<void> {
  await openSettings(page);
  await selectSetting(page, "默认展示模式", "列表");
  await expect.poll(async () => (await nativeSettings(page)).value.displayMode).toBe("list");
  await page.getByRole("button", { name: "返回上一页", exact: true }).click();
}
