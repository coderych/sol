import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { basename, join, toNamespacedPath } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type {
  BackupPreview,
  ClipboardContent,
  ClipboardHistoryItem,
  HistoryPage,
  HistoryQuery,
  PasteResult,
  PluginInstallDraft,
  PluginSessionInfo,
} from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const helper = fileURLToPath(new URL("../../fixtures/clipboard-content.ps1", import.meta.url));
const targetHelper = fileURLToPath(new URL("../../fixtures/clipboard-target.ps1", import.meta.url));
const lockHelper = fileURLToPath(new URL("../../fixtures/clipboard-lock.ps1", import.meta.url));
const image = fileURLToPath(
  new URL("../../../apps/desktop/src-tauri/icons/Square30x30Logo.png", import.meta.url),
);
const execute = promisify(execFile);
const pluginId = "com.sol.clipboard-test";
const permissions = ["clipboard:read", "clipboard:write", "clipboard:history", "clipboard:paste"];
type Reply<T> = { ok: boolean; result?: T; error?: { code: string } };
let sequence = 0;
function call<T>(view: Page, invocationId: string, method: string, params: object = {}) {
  return invoke<Reply<T>>(view, "plugin_bridge", {
    request: { requestId: `clipboard-${++sequence}`, invocationId, method, params },
  });
}
async function ok<T>(view: Page, invocationId: string, method: string, params: object = {}) {
  const reply = await call<T>(view, invocationId, method, params);
  expect(reply, JSON.stringify(reply.error)).toMatchObject({ ok: true });
  return reply.result!;
}
async function install(page: Page, native: NativeSession, grants = permissions) {
  const path = join(native.root, "clipboard-package");
  await mkdir(path, { recursive: true });
  for (const name of ["sol.plugin.json", "dist", "public"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
  manifest.id = pluginId;
  manifest.permissions = permissions;
  await writeFile(join(path, "sol.plugin.json"), JSON.stringify(manifest));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions: grants });
  return open(page, native);
}
async function open(page: Page, native: NativeSession) {
  const { invocationId, sessionId } = await invoke<{ invocationId: string; sessionId: string }>(
    page,
    "plugins_run",
    { request: { commandId: `${pluginId}:inspect`, query: `clipboard test ${++sequence}` } },
  );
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
  await expect(view.locator("pre")).toContainText(invocationId);
  return { view, invocationId, sessionId };
}
async function set(native: NativeSession, value: object) {
  const path = join(native.root, "clipboard-input.json");
  await writeFile(path, JSON.stringify(value));
  await execute(
    "powershell.exe",
    ["-NoProfile", "-STA", "-NonInteractive", "-File", helper, "-Mode", "set", "-Path", path],
    { windowsHide: true, timeout: 15000 },
  );
}
async function current() {
  const output = await execute(
    "powershell.exe",
    ["-NoProfile", "-STA", "-NonInteractive", "-File", helper, "-Mode", "read"],
    { windowsHide: true, timeout: 15000 },
  );
  return JSON.parse(output.stdout) as {
    text: string;
    html: string;
    rtf: string;
    files: string[];
    image: { width: number; height: number; pixel: number[] } | null;
  };
}
async function history(view: Page, id: string, query: HistoryQuery = {}) {
  return ok<HistoryPage>(view, id, "clipboard.history.list", { query });
}
async function copied(view: Page, id: string, preview: string) {
  let item: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      item = (await history(view, id, { query: preview })).items.find((item) =>
        item.preview.includes(preview),
      );
      return item?.snapshotState;
    })
    .not.toBeUndefined();
  return item!;
}
async function ready(view: Page, id: string, preview: string) {
  let item: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      item = (await history(view, id, { query: preview })).items.find((item) =>
        item.preview.includes(preview),
      );
      return item?.snapshotState;
    })
    .toBe("ready");
  return item!;
}
async function target(native: NativeSession) {
  const executable = join(native.root, "ClipboardTarget.exe");
  await execute(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-File", targetHelper, executable],
    { windowsHide: true, timeout: 15000 },
  );
  const child = spawn(executable, [], { windowsHide: false, stdio: "ignore" });
  const exited = once(child, "exit");
  const stop = async () => {
    if (child.exitCode === null) {
      child.kill();
      await exited;
    }
  };
  try {
    await expect
      .poll(() => {
        if (child.exitCode !== null) throw new Error(`回贴测试目标已退出：${child.exitCode}`);
        return readFile(join(native.root, "target.ready"), "utf8").catch(() => null);
      })
      .not.toBeNull();
    return stop;
  } catch (error) {
    await stop();
    throw error;
  }
}
async function pasted(native: NativeSession) {
  let value: unknown;
  await expect
    .poll(async () => {
      try {
        value = JSON.parse(await readFile(join(native.root, "target.paste.json"), "utf8"));
        return true;
      } catch {
        return false;
      }
    })
    .toBe(true);
  return value as {
    text: string;
    html: string;
    rtf: string;
    files: { name: string; path: string; bytes: string | null; directory: boolean }[];
    image?: { width: number; height: number; pixel: number[] };
  };
}
test.use({ preserveClipboard: true });

test("外部占用期间宿主写入不阻塞界面，读写失败保留旧快照，释放后监听补录新内容", async ({
  page,
  native,
}) => {
  const { view, invocationId } = await install(page, native);
  await ok(view, invocationId, "clipboard.writeText", { text: "previous snapshot" });
  await ok(view, invocationId, "clipboard.read");
  await ready(view, invocationId, "previous snapshot");
  const directory = join(native.root, "clipboard-lock");
  await mkdir(directory);
  const child = spawn(
    "powershell.exe",
    [
      "-STA",
      "-NoProfile",
      "-NonInteractive",
      "-File",
      lockHelper,
      directory,
      "captured after unlock",
    ],
    {
      windowsHide: true,
      stdio: "ignore",
    },
  );
  const exited = once(child, "exit");
  try {
    await expect
      .poll(() => readFile(join(directory, "clipboard-locked"), "utf8").catch(() => null))
      .toBe("ready");
    expect(await call(view, invocationId, "clipboard.read")).toMatchObject({
      ok: false,
      error: { code: "IO_ERROR" },
    });
    await expect(invoke(page, "clipboard_read")).rejects.toMatchObject({
      code: "clipboard_failed",
    });
    for (const command of ["clipboard_write_text", "commands_run"] as const) {
      await page.evaluate((command) => {
        const scope = globalThis as unknown as {
          __clipboardWrites: Promise<unknown[]>;
          __clipboardWritesFinished: number;
        };
        scope.__clipboardWritesFinished = 0;
        // 每个入口分别排队，其他入口尚未完成不能掩盖当前入口阻塞宿主的回归。
        scope.__clipboardWrites = Promise.all(
          Array.from({ length: 32 }, () =>
            window.__TAURI_INTERNALS__
              .invoke(
                command,
                command === "clipboard_write_text"
                  ? { text: "blocked host write" }
                  : { commandId: "sol:copy-text", query: "blocked host action" },
              )
              .then(
                () => ({ ok: true }),
                (error: unknown) => ({ ok: false, error }),
              )
              .finally(() => scope.__clipboardWritesFinished++),
          ),
        );
      }, command);
      expect(await invoke(page, "clipboard_latest")).toMatchObject({ text: "previous snapshot" });
      expect(await ok(view, invocationId, "host.getInfo")).toMatchObject({ sdkVersion: "0.1.0" });
      expect(
        await page.evaluate(
          () =>
            (globalThis as unknown as { __clipboardWritesFinished: number })
              .__clipboardWritesFinished,
        ),
      ).toBeLessThan(32);
      expect(
        await page.evaluate(
          () =>
            (globalThis as unknown as { __clipboardWrites: Promise<unknown[]> }).__clipboardWrites,
        ),
      ).toEqual(
        Array.from({ length: 32 }, () => ({
          ok: false,
          error: expect.objectContaining({
            code: command === "clipboard_write_text" ? "clipboard_failed" : "clipboard_unavailable",
          }),
        })),
      );
    }
    expect((await history(view, invocationId)).items.map((item) => item.preview)).toContain(
      "previous snapshot",
    );
  } finally {
    await writeFile(join(directory, "clipboard-unlock"), "unlock");
    await exited;
    expect(child.exitCode).toBe(0);
  }
  expect((await ready(view, invocationId, "captured after unlock")).content.primary).toMatchObject({
    kind: "text",
    text: "captured after unlock",
  });
});

test("SDK 写入进入历史，读取不新增历史；回粘更新时间且无目标不报错", async ({ page, native }) => {
  const { view, invocationId } = await install(page, native);
  const features = ["clipboard:read", "clipboard:write", "clipboard:history"];
  expect(await ok(view, invocationId, "host.getCapabilities", { features })).toEqual(
    features.map((feature) =>
      expect.objectContaining({
        feature,
        supported: true,
        authorized: true,
        osPermission: "not-required",
      }),
    ),
  );
  await view.evaluate(() => {
    const scope = globalThis as unknown as {
      __clipboardHistoryEvents: unknown[];
      __SOL_TRANSPORT__: {
        subscribe: (callback: (event: { type: string; payload: unknown }) => void) => void;
      };
    };
    scope.__clipboardHistoryEvents = [];
    scope.__SOL_TRANSPORT__.subscribe((event) => {
      if (event.type === "clipboard-history") scope.__clipboardHistoryEvents.push(event.payload);
    });
  });
  await ok(view, invocationId, "clipboard.writeText", { text: "read without history" });
  expect(await ok<ClipboardContent>(view, invocationId, "clipboard.read")).toMatchObject({
    primary: { kind: "text", text: "read without history" },
  });
  const written = await ready(view, invocationId, "read without history");
  await set(native, { text: "manual paste", html: "<b>manual paste</b>" });
  const item = await ready(view, invocationId, "manual paste");
  expect((await history(view, invocationId)).items.map((entry) => entry.id)).toEqual([
    item.id,
    written.id,
  ]);
  const events = await view.evaluate(
    () =>
      (globalThis as unknown as { __clipboardHistoryEvents: unknown[] }).__clipboardHistoryEvents,
  );
  expect(events.length).toBeGreaterThan(0);
  expect(events.every((event) => JSON.stringify(event) === "{}")).toBe(true);
  const stop = await target(native);
  const currentCall = await open(page, native);
  // 先把 Sol 置前，让 live target 保持为即将关闭的夹具而不是随后获得焦点的其他应用。
  await invoke(page, "window_show");
  await page.waitForTimeout(600);
  await stop();
  const result = await ok<PasteResult>(
    currentCall.view,
    currentCall.invocationId,
    "clipboard.paste",
    {
      itemId: written.id,
    },
  );
  // 目标已关闭：仍完成剪贴板写入，不把缺少目标当作错误。
  if (!result.pasted) {
    expect(result).toMatchObject({
      clipboardRestored: true,
    });
    expect(result.reason).toBeUndefined();
  }
  // 回粘会更新该条记录的复制时间，因此下一次查询时排到最前。
  expect(
    (await history(currentCall.view, currentCall.invocationId)).items.map((entry) => entry.id),
  ).toEqual([written.id, item.id]);
  expect((await current()).text).toBe("read without history");
});

test("分离窗口回贴成功后只收起窗口并保留会话", async ({ page, native }) => {
  const { view, invocationId, sessionId } = await install(page, native);
  await set(native, { text: "detached paste" });
  const item = await ready(view, invocationId, "detached paste");
  const stop = await target(native);
  try {
    await page.waitForTimeout(600); // 让后台跟踪记录目标应用，再切到分离窗口。
    await invoke(page, "plugin_control", { sessionId, action: "detach" });
    let shell: Page | undefined;
    await expect
      .poll(() => {
        shell = native.browser
          .contexts()[0]!
          .pages()
          .find((candidate) => candidate.url().includes(`sessionId=${sessionId}`));
        return !!shell;
      })
      .toBe(true);
    const label = `plugin-window-${sessionId}`;
    await expect
      .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label }))
      .toBe(true);
    // 外壳出现早于会话迁移完成；等到分离会话可用后再回贴。
    await expect
      .poll(async () => {
        try {
          return (await invoke<PluginSessionInfo>(shell!, "plugin_session", { sessionId }))
            .presentation;
        } catch {
          return null;
        }
      })
      .toBe("detached");
    const result = await ok<PasteResult>(view, invocationId, "clipboard.paste", {
      itemId: item.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    expect(await pasted(native)).toMatchObject({ text: "detached paste" });
    // 非固定分离窗口回贴后收起，但会话与页面保留。
    await expect
      .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label }))
      .toBe(false);
    expect(view.isClosed()).toBe(false);
    await expect
      .poll(async () => {
        try {
          return (await invoke<PluginSessionInfo>(shell!, "plugin_session", { sessionId }))
            .presentation;
        } catch {
          return null;
        }
      })
      .toBe("detached");
  } finally {
    await stop();
  }
});

test("固定分离窗口回贴成功后保持可见置顶，目标失效失败也不隐藏", async ({ page, native }) => {
  const { view, invocationId, sessionId } = await install(page, native);
  await set(native, { text: "pinned window paste" });
  const item = await ready(view, invocationId, "pinned window paste");
  await invoke(page, "plugin_control", { sessionId, action: "detach" });
  let header: Page | undefined;
  await expect
    .poll(() => {
      header = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes(`sessionId=${sessionId}`));
      return !!header;
    })
    .toBe(true);
  const label = `plugin-window-${sessionId}`;
  // 外壳页面出现早于会话完成迁移；重试到宿主接受该窗口的 pin 请求。
  await expect
    .poll(async () => {
      try {
        await invoke(header!, "plugin_control", { sessionId, action: "pin", value: true });
        return true;
      } catch {
        return false;
      }
    })
    .toBe(true);
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_always_on_top", { label }))
    .toBe(true);
  const stop = await target(native);
  try {
    const result = await ok<PasteResult>(view, invocationId, "clipboard.paste", {
      itemId: item.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    expect(await pasted(native)).toMatchObject({ text: "pinned window paste" });
    await page.waitForTimeout(300);
    expect(await invoke(page, "plugin:window|is_visible", { label })).toBe(true);
    expect(await invoke(page, "plugin:window|is_always_on_top", { label })).toBe(true);
    expect(view.isClosed()).toBe(false);
    expect(await invoke(header!, "plugin_session", { sessionId })).toMatchObject({
      sessionId,
      presentation: "detached",
    });
    // 停止夹具前先置前 Sol，让 live target 保持为即将关闭的夹具，失败目标才确定。
    await invoke(page, "window_show");
    await page.waitForTimeout(600);
  } finally {
    await stop();
  }
  // 目标关闭后转为纯复制：仍报告 pasted=false，固定窗口保持可见与置顶。
  const failed = await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: item.id });
  expect(failed, failed.reason).toMatchObject({ pasted: false, clipboardRestored: true });
  await page.waitForTimeout(300);
  expect(await invoke(page, "plugin:window|is_visible", { label })).toBe(true);
  expect(await invoke(page, "plugin:window|is_always_on_top", { label })).toBe(true);
  expect(view.isClosed()).toBe(false);
});

test("快照保存中断后重启标记部分完成，保留已保存文件并拒绝部分回贴", async ({ page, native }) => {
  const initial = await install(page, native);
  const sources = [join(native.files, "saved.txt"), join(native.files, "interrupted.txt")];
  for (const source of sources) await writeFile(source, "snapshot bytes");
  await set(native, { files: sources });
  const item = await ready(initial.view, initial.invocationId, "saved.txt");
  await native.terminate();
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    const row = db.prepare("SELECT payload_json FROM clipboard_item WHERE id=?").get(item.id) as {
      payload_json: string;
    };
    const payload = JSON.parse(row.payload_json);
    const interrupted = payload.paths[1];
    db.prepare("DELETE FROM clipboard_asset WHERE item_id=? AND asset_id=?").run(
      item.id,
      interrupted.snapshotAssetId,
    );
    delete interrupted.snapshotAssetId;
    interrupted.availability = "saving";
    db.prepare("UPDATE clipboard_item SET payload_json=?,snapshot_state='saving' WHERE id=?").run(
      JSON.stringify(payload),
      item.id,
    );
  } finally {
    db.close();
  }
  page = await native.restart();
  const { view, invocationId } = await open(page, native);
  const recovered = await ok<ClipboardHistoryItem>(view, invocationId, "clipboard.history.get", {
    itemId: item.id,
  });
  expect(recovered).toMatchObject({
    snapshotState: "partial",
    snapshotError: { code: "IO_ERROR" },
    content: {
      primary: {
        kind: "paths",
        items: [
          { name: "saved.txt", availability: "available", snapshotAssetId: expect.any(String) },
          { name: "interrupted.txt", availability: "failed", error: { code: "IO_ERROR" } },
        ],
      },
    },
  });
  await ok(view, invocationId, "clipboard.writeText", { text: "interrupted sentinel" });
  expect(
    await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: item.id }),
  ).toMatchObject({
    pasted: false,
    clipboardRestored: false,
  });
  expect((await current()).text).toBe("interrupted sentinel");
});

test("剪贴板默认美化 JSON，收藏不置顶且可单独筛选", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  const original = '{"preview":1}';
  await set(native, { text: original });
  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  const pages = () => native.browser.contexts()[0]!.pages();
  const isClipboard = (view: Page) => view.url().includes("com.sol.clipboard/dist/index.html");
  await expect.poll(() => pages().some(isClipboard)).toBe(true);
  const view = pages().find(isClipboard)!;
  const beautify = view.getByRole("button", { name: "美化预览" });
  await expect(beautify).toHaveAttribute("aria-pressed", "true");
  await expect(view.locator("pre")).toContainText('"preview": 1');
  await beautify.click();
  await expect(beautify).toHaveAttribute("aria-pressed", "false");
  await expect(view.getByLabel("剪贴板条目预览")).toHaveText(original);
  const favorite = view.getByRole("button", { name: "收藏", exact: true });
  await favorite.click();
  await expect(favorite).toHaveAttribute("aria-pressed", "true");

  await set(native, { text: "new clipboard item" });
  const rows = view.getByRole("list", { name: "剪贴板历史" }).getByRole("listitem");
  await expect(rows.first()).toContainText("new clipboard item");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(1)).toContainText(original);
  await expect(rows.nth(1).getByTitle("已收藏")).toBeVisible();
  await view.getByRole("button", { name: "仅看收藏" }).click();
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText(original);

  await view.getByRole("button", { name: "仅看收藏" }).click();
  for (let index = 0; index < 6; index += 1) {
    const text = `scroll item ${index}`;
    await set(native, { text });
    await expect(rows.first()).toContainText(text);
  }
  await expect(rows).toHaveCount(8);
  await view
    .getByLabel("剪贴板历史列表")
    .locator('[data-slot="scroll-area-viewport"]')
    .evaluate((node) => (node.style.maxHeight = "116px"));
  await rows.first().getByRole("button").click();
  const list = view.getByRole("list", { name: "剪贴板历史" });
  const selected = list.locator('[data-selected="true"]');
  const gap = (edge: "top" | "bottom") =>
    selected.evaluate((node, edge) => {
      const frame = node.closest('[data-slot="scroll-area-viewport"]')!.getBoundingClientRect();
      const row = node.getBoundingClientRect();
      return edge === "top" ? row.top - frame.top : frame.bottom - row.bottom;
    }, edge);
  for (let index = 0; index < 4; index += 1) await list.press("ArrowDown");
  await expect(selected).toContainText("scroll item 1");
  expect(await gap("bottom")).toBeGreaterThanOrEqual(7);
  for (let index = 0; index < 3; index += 1) await list.press("ArrowUp");
  await expect(selected).toContainText("scroll item 4");
  expect(await gap("top")).toBeGreaterThanOrEqual(7);
});

test("切换标签复用已加载记录，历史变化后重新查询", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  await set(native, { text: "tab cache record" });
  await invoke(page, "plugins_run", { request: { commandId: "com.sol.clipboard:history" } });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().some((view) => view.url().includes("com.sol.clipboard/dist/index.html")))
    .toBe(true);
  const view = pages().find((candidate) =>
    candidate.url().includes("com.sol.clipboard/dist/index.html"),
  )!;
  await expect(view.getByRole("list", { name: "剪贴板历史" })).toContainText("tab cache record");
  await view.evaluate(() => {
    const scope = globalThis as any;
    scope.__historyQueries = [];
    const transport = scope.__SOL_TRANSPORT__;
    const original = transport.invoke;
    transport.invoke = (request: { method: string; params: unknown }) => {
      if (request.method === "clipboard.history.list") scope.__historyQueries.push(request.params);
      return original(request);
    };
  });
  const count = () => view.evaluate(() => (globalThis as any).__historyQueries.length as number);
  await view.getByRole("button", { name: "文本", exact: true }).click();
  await expect.poll(count).toBe(1);
  await expect(view.getByRole("list", { name: "剪贴板历史" })).toContainText("tab cache record");
  await view.getByRole("button", { name: "全部", exact: true }).click();
  await view.getByRole("button", { name: "文本", exact: true }).click();
  await expect(view.getByRole("list", { name: "剪贴板历史" })).toContainText("tab cache record");
  expect(await count()).toBe(1);
  await set(native, { text: "new tab cache record" });
  await expect(view.getByRole("list", { name: "剪贴板历史" })).toContainText(
    "new tab cache record",
  );
  expect(await count()).toBeGreaterThan(1);
});

test("第一页重复复制保留一条并即时刷新", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  await set(native, { text: "repeat older" });
  await set(native, { text: "repeat newer" });
  await page.waitForTimeout(600);
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes("com.sol.clipboard/dist/index.html"));
      return !!view;
    })
    .toBe(true);
  const rows = view!.getByRole("list", { name: "剪贴板历史" }).getByRole("listitem");
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("repeat newer");
  await expect(rows.nth(1)).toContainText("repeat older");

  await set(native, { text: "repeat older" });
  await page.waitForTimeout(600);
  await expect(rows.first()).toContainText("repeat older");
  await expect(rows).toHaveCount(2);
});

test("后续页面重复复制保持视野，回到第一页后刷新", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", { token: draft.token, permissions: draft.permissions });
  for (let index = 0; index < 8; index += 1) {
    await set(native, { text: `page item ${index}` });
    await page.waitForTimeout(200);
  }
  await page.waitForTimeout(600);
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes("com.sol.clipboard/dist/index.html"));
      return !!view;
    })
    .toBe(true);
  const rows = view!.getByRole("list", { name: "剪贴板历史" }).getByRole("listitem");
  await expect.poll(() => rows.count()).toBeGreaterThanOrEqual(8);
  const initialCount = await rows.count();
  await expect(rows.first()).toContainText("page item 7");
  const viewport = view!.getByLabel("剪贴板历史列表").locator('[data-slot="scroll-area-viewport"]');
  await viewport.evaluate((node) => (node.style.maxHeight = "116px"));
  await viewport.evaluate((node) => (node.scrollTop = node.scrollHeight));
  await page.waitForTimeout(100);

  await set(native, { text: "page item 0" });
  await page.waitForTimeout(600);
  await expect(rows.first()).toContainText("page item 7");
  await expect(rows).toHaveCount(initialCount);

  await viewport.evaluate((node) => (node.scrollTop = 0));
  await expect(rows.first()).toContainText("page item 0");
  await expect(rows).toHaveCount(initialCount);
});

test("真实富文本采集、分页和收藏；重复写回不新增历史，重启保持内容", async ({ page, native }) => {
  let { view, invocationId } = await install(page, native);
  await set(native, {
    text: "rich clipboard",
    html: "<b>rich clipboard</b>",
    rtf: "{\\rtf1\\ansi\\b rich clipboard}",
  });
  const rich = await ready(view, invocationId, "rich clipboard");
  expect(rich.content.primary).not.toMatchObject({ html: expect.stringContaining("\0") });
  expect(rich.content.primary).toMatchObject({
    kind: "text",
    text: "rich clipboard",
    html: expect.stringContaining("<b>rich clipboard</b>"),
    rtf: "{\\rtf1\\ansi\\b rich clipboard}",
  });
  await ok(view, invocationId, "clipboard.history.pin", { itemId: rich.id, pinned: true });
  await ok(view, invocationId, "clipboard.write", { content: rich.content });
  const external = await current();
  expect(external, JSON.stringify(external)).toMatchObject({
    text: "rich clipboard",
    html: expect.stringContaining("<b>rich clipboard</b>"),
    rtf: expect.stringContaining("\\b rich clipboard"),
  });
  await set(native, { text: "second clipboard" });
  await ready(view, invocationId, "second clipboard");
  await set(native, { text: "second clipboard" });
  await expect.poll(async () => (await history(view, invocationId)).items.length).toBe(2);
  const first = await history(view, invocationId, { limit: 1 });
  expect(first.items[0]!.preview).toBe("second clipboard");
  expect(first.nextCursor).toBeTruthy();
  const second = await history(view, invocationId, { limit: 1, cursor: first.nextCursor });
  expect(second.items[0]!.id).toBe(rich.id);
  expect(
    await call(view, invocationId, "clipboard.history.list", {
      query: { cursor: first.nextCursor, query: "different" },
    }),
  ).toMatchObject({ ok: false, error: { code: "INVALID_ARGUMENT" } });
  expect(
    (await history(view, invocationId, { pinnedOnly: true })).items.map((item) => item.id),
  ).toEqual([rich.id]);
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        clipboardHistory: { ...snapshot.value.clipboardHistory, maxItems: 1, retentionDays: 1 },
      },
      expectedRevision: snapshot.revision,
    },
  });
  const db = new DatabaseSync(join(native.root, "sol.db"));
  try {
    db.prepare("UPDATE clipboard_item SET created_at=1 WHERE id=?").run(rich.id);
  } finally {
    db.close();
  }
  await set(native, { text: "third clipboard" });
  await ready(view, invocationId, "third clipboard");
  expect((await history(view, invocationId)).items.map((item) => item.id)).toContain(rich.id);
  expect((await history(view, invocationId)).items).toHaveLength(2);
  page = await native.restart();
  ({ view, invocationId } = await open(page, native));
  const restored = await ok<ClipboardHistoryItem>(view, invocationId, "clipboard.history.get", {
    itemId: rich.id,
  });
  expect(restored).toMatchObject({ pinned: true, content: rich.content });
});

test("重复写回富文本时外部 OLE 读取保留 HTML 原始字节", async ({ page, native }, testInfo) => {
  const { view, invocationId } = await install(page, native);
  await set(native, {
    text: "rich clipboard",
    html: "<b>rich clipboard</b>",
    rtf: "{\\rtf1\\ansi\\b rich clipboard}",
  });
  const item = await ready(view, invocationId, "rich clipboard");
  await ok(view, invocationId, "clipboard.write", { content: item.content });
  const path = join(native.files, "html-probe.json");
  const readyPath = join(native.files, "html-probe-ready");
  await writeFile(path, JSON.stringify({ html: "<b>rich clipboard</b>", ready: readyPath }));
  const probe = execute(
    "powershell.exe",
    ["-NoProfile", "-STA", "-NonInteractive", "-File", helper, "-Mode", "probe", "-Path", path],
    { windowsHide: true, timeout: 30000 },
  ).then(
    (output) => ({ output }),
    (error: unknown) => ({ error }),
  );
  try {
    await expect.poll(() => readFile(readyPath, "utf8").catch(() => null)).toBe("ready");
    for (let index = 0; index < 50; index++) {
      await ok(view, invocationId, "clipboard.write", { content: item.content });
    }
    const outcome = await probe;
    if ("error" in outcome) throw outcome.error;
    const diagnosticPath = testInfo.outputPath("clipboard-ole-probe.json");
    await writeFile(diagnosticPath, outcome.output.stdout);
    await testInfo.attach("clipboard-ole-probe.json", {
      path: diagnosticPath,
      contentType: "application/json",
    });
    const result = JSON.parse(outcome.output.stdout);
    expect(result, JSON.stringify(result)).toMatchObject({ successful: 1000 });
    expect((await history(view, invocationId)).items.map((entry) => entry.id)).toEqual([item.id]);
  } finally {
    await probe;
  }
});

test("原文件删除后回贴文件对象并保持原名和字节；历史删除不回收已回贴租约", async ({
  page,
  native,
}) => {
  const { view, invocationId } = await install(page, native);
  const source = join(native.files, "original.txt");
  const bytes = Buffer.from("original file bytes\n");
  await writeFile(source, bytes);
  await set(native, {
    files: [source],
    image,
    text: "file and image",
    html: "<b>file and image</b>",
    rtf: "{\\rtf1\\ansi\\b file and image}",
  });
  const item = await ready(view, invocationId, "original.txt");
  expect(item.content.primary).toMatchObject({
    kind: "paths",
    items: [
      {
        kind: "file",
        name: "original.txt",
        availability: "available",
        snapshotAssetId: expect.any(String),
        byteSize: bytes.length,
        modifiedAt: expect.any(Number),
      },
    ],
  });
  await rm(source);
  const stop = await target(native);
  try {
    const current = await open(page, native);
    const result = await ok<PasteResult>(current.view, current.invocationId, "clipboard.paste", {
      itemId: item.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    const received = await pasted(native);
    expect(received).toMatchObject({
      text: "file and image",
      html: expect.stringContaining("<b>file and image</b>"),
      rtf: expect.stringContaining("\\b file and image"),
      image: { width: 30, height: 30 },
    });
    expect(received.files).toMatchObject([
      { name: "original.txt", bytes: bytes.toString("base64"), directory: false },
    ]);
    const lease = received.files[0]!.path;
    // 回贴写入的租约文件不应被监听线程录成新的文件记录。
    await expect
      .poll(async () =>
        (await history(current.view, current.invocationId)).items.map((entry) => entry.id),
      )
      .toEqual([item.id]);
    await ok(current.view, current.invocationId, "clipboard.history.remove", {
      itemIds: [item.id],
    });
    expect(await readFile(lease)).toEqual(bytes);
    expect(
      await ok(current.view, current.invocationId, "clipboard.history.get", { itemId: item.id }),
    ).toBeNull();
    page = await native.restart();
    expect(await readFile(lease)).toEqual(bytes);
  } finally {
    await stop();
  }
});

test("图像、文本和富格式同时写入，实际目标接收富文本与图像", async ({ page, native }) => {
  const initial = await install(page, native);
  await set(native, {
    image,
    text: "image and text",
    html: "<b>image and text</b>",
    rtf: "{\\rtf1\\ansi\\b image and text}",
  });
  let item: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      item = (await history(initial.view, initial.invocationId, { kinds: ["image"] })).items[0];
      return item?.snapshotState;
    })
    .toBe("ready");
  expect(item!.content.primary).toMatchObject({
    kind: "image",
    width: 30,
    height: 30,
    byteSize: expect.any(Number),
  });
  expect(item!.content.alternatives).toEqual([
    expect.objectContaining({ kind: "text", text: "image and text" }),
  ]);
  const stop = await target(native);
  try {
    const { view, invocationId } = await open(page, native);
    const result = await ok<PasteResult>(view, invocationId, "clipboard.paste", {
      itemId: item!.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    expect(await pasted(native)).toMatchObject({
      text: "image and text",
      html: expect.stringContaining("<b>image and text</b>"),
      rtf: expect.stringContaining("\\b image and text"),
      image: { width: 30, height: 30 },
    });
    expect(await current()).toMatchObject({
      text: "image and text",
      image: { width: 30, height: 30 },
    });
  } finally {
    await stop();
  }
});

test("单图片文件按图片入库并可回贴图像，不保留临时文件引用", async ({ page, native }) => {
  const { view, invocationId } = await install(page, native);
  await set(native, { files: [image] });
  let item: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      item = (await history(view, invocationId)).items[0];
      return item?.snapshotState;
    })
    .toBe("ready");
  expect(item!.content.primary).toMatchObject({
    kind: "image",
    width: 30,
    height: 30,
    byteSize: expect.any(Number),
  });
  expect(item!.content.alternatives).toEqual([]);
  await set(native, { text: "after image" });
  await ready(view, invocationId, "after image");
  await ok(view, invocationId, "clipboard.writeImage", {
    assetId: item!.content.primary.kind === "image" ? item!.content.primary.assetId : "",
  });
  let written: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      written = (await history(view, invocationId, { kinds: ["image"] })).items.find(
        (entry) => entry.id !== item!.id,
      );
      return written?.snapshotState;
    })
    .toBe("ready");
  expect(written!.content.primary).toMatchObject({ kind: "image", width: 30, height: 30 });
  const stop = await target(native);
  try {
    const restored = await open(page, native);
    const result = await ok<PasteResult>(restored.view, restored.invocationId, "clipboard.paste", {
      itemId: item!.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    expect(await pasted(native)).toMatchObject({ image: { width: 30, height: 30 } });
    expect(await current()).toMatchObject({ files: [], image: { width: 30, height: 30 } });
  } finally {
    await stop();
  }
});

test("同时提供图片与临时文件的复制（如微信）仍按图片入库", async ({ page, native }) => {
  const { view, invocationId } = await install(page, native);
  await set(native, { files: [image], image });
  let item: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      item = (await history(view, invocationId)).items[0];
      return item?.snapshotState;
    })
    .toBe("ready");
  expect(item!.content.primary).toMatchObject({
    kind: "image",
    width: 30,
    height: 30,
    byteSize: expect.any(Number),
  });
  expect(item!.content.alternatives).toEqual([]);
  const stop = await target(native);
  try {
    const restored = await open(page, native);
    const result = await ok<PasteResult>(restored.view, restored.invocationId, "clipboard.paste", {
      itemId: item!.id,
    });
    expect(result, result.reason).toMatchObject({ pasted: true, clipboardRestored: true });
    expect(await pasted(native)).toMatchObject({ image: { width: 30, height: 30 } });
    expect(await current()).toMatchObject({ files: [], image: { width: 30, height: 30 } });
  } finally {
    await stop();
  }
});

test("超过 3 MB 的文件保留原路径并以文件回贴", async ({ page, native }) => {
  const { view, invocationId } = await install(page, native);
  const source = join(native.files, "large-reference.bin");
  const size = 3 * 1024 * 1024 + 1;
  await writeFile(source, Buffer.alloc(size));
  await set(native, { files: [source] });
  const item = await ready(view, invocationId, "large-reference.bin");
  expect(item.content.primary).toMatchObject({
    kind: "paths",
    items: [{ name: "large-reference.bin", byteSize: size, availability: "available" }],
  });
  if (item.content.primary.kind !== "paths") throw new Error("expected paths");
  expect(item.content.primary.items[0]?.snapshotAssetId).toBeUndefined();
  const result = await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: item.id });
  expect(result.clipboardRestored).toBe(true);
  expect(await ok<ClipboardContent>(view, invocationId, "clipboard.read")).toMatchObject({
    primary: { kind: "paths", items: [{ displayPath: source }] },
  });
  await rm(source);
  const missing = await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: item.id });
  expect(missing).toMatchObject({
    clipboardRestored: false,
    reason: expect.stringContaining("TARGET_UNAVAILABLE"),
  });
});

test("单文件、总容量与目录失效拒绝整条回贴；历史和回贴授权独立", async ({ page, native }) => {
  let { view, invocationId } = await install(page, native);
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        clipboardHistory: {
          ...snapshot.value.clipboardHistory,
          maxFileBytes: 60,
          maxTotalFileBytes: 80,
        },
      },
      expectedRevision: snapshot.revision,
    },
  });
  const a = join(native.files, "quota-a.txt"),
    b = join(native.files, "quota-b.txt"),
    big = join(native.files, "too-big.txt");
  await writeFile(a, "a".repeat(50));
  await writeFile(b, "b".repeat(50));
  await writeFile(big, "c".repeat(61));
  await set(native, { files: [a, b] });
  let partial = await copied(view, invocationId, "quota-a.txt");
  await expect
    .poll(async () => {
      partial = await ok<ClipboardHistoryItem>(view, invocationId, "clipboard.history.get", {
        itemId: partial.id,
      });
      return partial.snapshotState;
    })
    .toBe("partial");
  expect(partial.snapshotError?.code).toBe("QUOTA_EXCEEDED");
  expect(
    await call(view, invocationId, "clipboard.history.unknown", {
      content: { primary: { kind: "text", text: "must not write" }, alternatives: [] },
    }),
  ).toMatchObject({ ok: false, error: { code: "UNSUPPORTED_FEATURE" } });
  await ok(view, invocationId, "clipboard.writeText", { text: "unchanged sentinel" });
  expect(
    await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: partial.id }),
  ).toMatchObject({ pasted: false, clipboardRestored: false });
  expect((await current()).text).toBe("unchanged sentinel");
  await set(native, { files: [big] });
  let failed = await copied(view, invocationId, "too-big.txt");
  await expect
    .poll(async () => {
      failed = await ok<ClipboardHistoryItem>(view, invocationId, "clipboard.history.get", {
        itemId: failed.id,
      });
      return failed.snapshotState;
    })
    .toBe("failed");
  expect(failed.snapshotError?.code).toBe("QUOTA_EXCEEDED");
  const folder = join(native.files, "folder-reference");
  await mkdir(folder);
  await set(native, { files: [folder] });
  const directory = await ready(view, invocationId, "folder-reference");
  await rm(folder, { recursive: true });
  expect(
    await ok<PasteResult>(view, invocationId, "clipboard.paste", { itemId: directory.id }),
  ).toMatchObject({
    pasted: false,
    clipboardRestored: false,
    reason: expect.stringContaining("TARGET_UNAVAILABLE"),
  });
  expect(await call(view, "old", "clipboard.paste", { itemId: directory.id })).toMatchObject({
    ok: false,
    error: { code: "INVALID_CONTEXT" },
  });
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  ({ view, invocationId } = await install(page, native, ["clipboard:paste"]));
  const features = ["clipboard:read", "clipboard:write", "clipboard:history"];
  expect(await ok(view, invocationId, "host.getCapabilities", { features })).toEqual(
    features.map((feature) =>
      expect.objectContaining({ feature, supported: true, authorized: false }),
    ),
  );
  expect(await call(view, invocationId, "clipboard.paste", { itemId: directory.id })).toMatchObject(
    { ok: false, error: { code: "PERMISSION_DENIED" } },
  );
  expect(await call(view, invocationId, "clipboard.history.list", { query: {} })).toMatchObject({
    ok: false,
    error: { code: "PERMISSION_DENIED" },
  });
});

test("持久文件与图像历史进入备份，恢复并重新授权后资产和回贴仍可用", async ({ page, native }) => {
  let { view, invocationId } = await install(page, native);
  const source = join(native.files, "backup-history.txt");
  await writeFile(source, "durable backup bytes");
  await set(native, { files: [source] });
  const file = await ready(view, invocationId, "backup-history.txt");
  await set(native, { image });
  let picture: ClipboardHistoryItem | undefined;
  await expect
    .poll(async () => {
      picture = (await history(view, invocationId, { kinds: ["image"] })).items[0];
      return picture?.snapshotState;
    })
    .toBe("ready");
  const path = join(native.root, "history-backup.zip");
  await invoke(page, "backups_export", { path });
  await ok(view, invocationId, "clipboard.history.remove", { itemIds: [file.id, picture!.id] });
  await rm(source);
  const preview = await invoke<BackupPreview>(page, "backups_prepare", { path });
  expect(preview.assets).toBe(2);
  await invoke(page, "backups_schedule", { token: preview.token });
  page = await native.restart();
  const db = new DatabaseSync(join(native.root, "sol.db"), { readOnly: true });
  try {
    expect(db.prepare("SELECT count(*) AS count FROM clipboard_asset").get()).toEqual({ count: 2 });
    expect(
      db.prepare("SELECT count(*) AS count FROM asset WHERE owner_plugin_id IS NULL").get(),
    ).toEqual({ count: 2 });
  } finally {
    db.close();
  }
  await invoke(page, "plugins_uninstall", { pluginId, removeData: false });
  ({ view, invocationId } = await install(page, native));
  const restored = await ok<ClipboardHistoryItem>(view, invocationId, "clipboard.history.get", {
    itemId: file.id,
  });
  expect(restored.content.primary).toMatchObject({
    kind: "paths",
    items: [{ name: basename(source), availability: "available" }],
  });
  await ok(view, invocationId, "clipboard.write", { content: restored.content });
  const actual = await current();
  expect(actual.files).toHaveLength(1);
  expect(await readFile(toNamespacedPath(actual.files[0]!))).toEqual(
    Buffer.from("durable backup bytes"),
  );
  const restoredImage = await ok<ClipboardHistoryItem>(
    view,
    invocationId,
    "clipboard.history.get",
    { itemId: picture!.id },
  );
  await ok(view, invocationId, "clipboard.write", { content: restoredImage.content });
  expect((await current()).image).toMatchObject({ width: 30, height: 30 });
});

test("真实剪贴板插件的分离窗口可以直接回贴", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: draft.permissions,
  });
  await set(native, { text: "detached ui paste" });
  const { sessionId } = await invoke<{ sessionId: string }>(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes("com.sol.clipboard/dist/index.html"));
      return !!view;
    })
    .toBe(true);
  const item = view!.locator('button[aria-label^="粘贴文本"]').first();
  await expect(item).toBeVisible();
  await invoke(page, "plugin_control", { sessionId, action: "detach" });
  const label = `plugin-window-${sessionId}`;
  await expect.poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label })).toBe(true);
  let shell: Page | undefined;
  await expect
    .poll(() => {
      shell = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes(`sessionId=${sessionId}`));
      return !!shell;
    })
    .toBe(true);
  // 关闭按钮只收起分离窗口；重新运行同一指令恢复后再回贴。
  await invoke(shell!, "plugin_control", { sessionId, action: "hide" });
  await expect.poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label })).toBe(false);
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  await expect.poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label })).toBe(true);
  await expect(item).toBeVisible();
  const stop = await target(native);
  try {
    await page.waitForTimeout(600); // 让后台跟踪记录回贴目标。
    await item.click();
    await expect
      .poll(async () => {
        try {
          return JSON.parse(await readFile(join(native.root, "target.paste.json"), "utf8")).text;
        } catch {
          return null;
        }
      })
      .toBe("detached ui paste");
    // 非固定分离窗口回贴后收起，页面仍保留。
    await expect
      .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label }))
      .toBe(false);
  } finally {
    await stop();
  }
  // Header 回车与点击一致：直接粘贴当前选中项。用新的前台目标夹具保证焦点确定。
  await rm(join(native.root, "target.ready"), { force: true });
  await rm(join(native.root, "target.paste.json"), { force: true });
  const stopAgain = await target(native);
  try {
    await page.waitForTimeout(600);
    await invoke(page, "plugins_run", {
      request: { commandId: "com.sol.clipboard:history" },
    });
    await expect
      .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label }))
      .toBe(true);
    await shell!.getByPlaceholder("搜索剪贴板文本、文件名或路径…", { exact: true }).press("Enter");
    await expect
      .poll(async () => {
        try {
          return JSON.parse(await readFile(join(native.root, "target.paste.json"), "utf8")).text;
        } catch {
          return null;
        }
      })
      .toBe("detached ui paste");
  } finally {
    await stopAgain();
  }
});

test("剪贴板记录可拖入自定义分组，并可拖到垃圾桶删除", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: draft.permissions,
  });
  await set(native, { text: "drag to delete" });
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find((candidate) => candidate.url().includes("com.sol.clipboard/dist/index.html"));
      return !!view;
    })
    .toBe(true);
  const row = view!.getByRole("button", { name: "选择文本：drag to delete", exact: true });
  await expect(row).toBeVisible();

  await view!.getByRole("button", { name: "新建分组 Tab", exact: true }).click();
  const name = view!.getByRole("textbox", { name: "新建分组名称", exact: true });
  await name.fill("临时分组");
  await name.press("Enter");
  const tab = view!.getByRole("button", { name: "临时分组", exact: true });
  await expect(tab).toBeVisible();

  const source = (await row.boundingBox())!;
  const tabBox = (await tab.boundingBox())!;
  await view!.mouse.move(source.x + source.width / 2, source.y + source.height / 2);
  await view!.mouse.down();
  await view!.mouse.move(tabBox.x + tabBox.width / 2, tabBox.y + tabBox.height / 2, {
    steps: 8,
  });
  await view!.mouse.up();
  await tab.click();
  await expect(row).toBeVisible();

  const grouped = (await row.boundingBox())!;
  await view!.mouse.move(grouped.x + grouped.width / 2, grouped.y + grouped.height / 2);
  await view!.mouse.down();
  await view!.mouse.move(grouped.x + grouped.width / 2 + 12, grouped.y + grouped.height / 2, {
    steps: 2,
  });
  const trash = view!.locator("[data-clipboard-trash]");
  await expect(trash).toBeVisible();
  const trashBox = (await trash.boundingBox())!;
  await view!.mouse.move(trashBox.x + trashBox.width / 2, trashBox.y + trashBox.height / 2, {
    steps: 8,
  });
  await view!.mouse.up();
  await expect(row).toHaveCount(0);
});

test("剪贴板快捷键直接唤起后 ESC 隐藏启动器", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: draft.permissions,
  });
  const current = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...current.value,
        quickActions: [
          {
            id: "qa-e2e-clipboard",
            accelerator: "Ctrl+Alt+Shift+F8",
            kind: "command",
            commandId: "com.sol.clipboard:history",
            query: null,
            target: null,
            title: null,
            enabled: true,
          },
        ],
      },
      expectedRevision: current.revision,
    },
  });
  await invoke(page, "window_hide");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F8}')",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  let view: Page | undefined;
  await expect
    .poll(() => {
      view = native.browser
        .contexts()[0]!
        .pages()
        .find(
          (candidate) =>
            candidate.url().includes("com.sol.clipboard/dist/index.html") && !candidate.isClosed(),
        );
      return !!view;
    })
    .toBe(true);
  // 没有来路：直接快捷键唤起的插件 ESC 隐藏整个启动器。
  await view!.keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  // 再次快捷键唤起：内容页必须重新可见，不能只显示外壳（白屏）。
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F8}')",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(true);
  await expect.poll(() => view!.evaluate(() => document.visibilityState)).toBe("visible");
  // Header ESC 不转发给插件回调，避免 window.close 抢先返回搜索。
  await view!.evaluate(() => {
    const transport = (
      globalThis as unknown as {
        __SOL_TRANSPORT__: {
          subscribe(callback: (event: { type: string; payload: { key?: string } }) => void): void;
          invoke(request: { requestId: string; method: string }): Promise<unknown>;
        };
      }
    ).__SOL_TRANSPORT__;
    transport.subscribe((event) => {
      if (event.type === "header-key" && event.payload.key === "Escape") {
        void transport.invoke({ requestId: "legacy-header-close", method: "window.close" });
      }
    });
  });
  await page.getByPlaceholder("搜索剪贴板文本、文件名或路径…", { exact: true }).press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F8}')",
    ],
    { windowsHide: true, timeout: 15_000 },
  );
  await expect.poll(() => view!.evaluate(() => document.visibilityState)).toBe("visible");
  // 旧版插件还在隐藏输入框的 target 阶段消费 ESC，宿主必须先决定导航。
  await view!.evaluate(() => {
    const proxy = document.querySelector<HTMLInputElement>('[aria-label="搜索剪贴板历史"]')!;
    proxy.addEventListener("keydown", (event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      void window.__TAURI_INTERNALS__.invoke("plugin_bridge", {
        request: { requestId: "legacy-proxy-close", method: "window.close" },
      });
    });
    proxy.focus();
  });
  await view!.keyboard.press("Escape");
  await expect
    .poll(() => invoke<boolean>(page, "plugin:window|is_visible", { label: "main" }))
    .toBe(false);
  const latest = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...latest.value, quickActions: [] },
      expectedRevision: latest.revision,
    },
  });
});

test("窗口交互按直觉退栈、重置并按隐藏来源恢复", async ({ page, native }) => {
  const pkg = fileURLToPath(new URL("../../../plugins/clipboard/", import.meta.url));
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: pkg });
  await invoke(page, "plugins_install", {
    token: draft.token,
    permissions: draft.permissions,
  });
  const snapshot = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: {
        ...snapshot.value,
        quickActions: [
          {
            id: "qa-e2e-window-flow",
            accelerator: "Ctrl+Alt+Shift+F8",
            kind: "command",
            commandId: "com.sol.clipboard:history",
            query: null,
            target: null,
            title: null,
            enabled: true,
          },
        ],
      },
      expectedRevision: snapshot.revision,
    },
  });
  const shortcut = () =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F8}')",
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  const visible = (label: string) => invoke<boolean>(page, "plugin:window|is_visible", { label });
  const minimized = (label: string) =>
    invoke<boolean>(page, "plugin:window|is_minimized", { label });
  const content = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .find(
        (candidate) =>
          candidate.url().includes("com.sol.clipboard/dist/index.html") && !candidate.isClosed(),
      );
  const hasContent = () => content() !== undefined;
  const searchBox = page.getByRole("combobox", { name: "搜索应用", exact: true });
  const mainShortcut = () =>
    execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$shell = New-Object -ComObject WScript.Shell; $shell.SendKeys('^%+{F11}')",
      ],
      { windowsHide: true, timeout: 15_000 },
    );
  const ready = async () => {
    await expect.poll(hasContent).toBe(true);
    await expect.poll(() => visible("main")).toBe(true);
    await expect.poll(() => content()!.evaluate(() => document.visibilityState)).toBe("visible");
    await expect(searchBox).toBeHidden();
  };

  // 1. 搜索 → 设置 → 剪贴板快捷键 → ESC 回设置 → ESC 回搜索。
  await invoke(page, "commands_run", { commandId: "sol:settings" });
  await expect(page.getByRole("button", { name: "常规", exact: true })).toBeVisible();
  await shortcut();
  await ready();
  await content()!.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "常规", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(searchBox).toBeVisible();

  // 2/5. 快捷键直接唤起 → ESC 隐藏。
  await invoke(page, "window_hide");
  await shortcut();
  await ready();
  await content()!.keyboard.press("Escape");
  await expect.poll(() => visible("main")).toBe(false);

  // 3/6. 从搜索打开剪贴板 → 剪贴板快捷键隐藏 → 主快捷键回到搜索。
  await invoke(page, "window_show");
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  await ready();
  await shortcut();
  await expect.poll(() => visible("main")).toBe(false);
  await mainShortcut();
  await expect.poll(() => visible("main")).toBe(true);
  await expect(searchBox).toBeVisible();

  // 7. 快捷键唤起 → 主快捷键隐藏/恢复插件 → ESC 回搜索。
  await invoke(page, "window_hide");
  await shortcut();
  await ready();
  await mainShortcut();
  await expect.poll(() => visible("main")).toBe(false);
  await mainShortcut();
  await ready();
  await content()!.keyboard.press("Escape");
  await expect(searchBox).toBeVisible();
  await expect.poll(() => visible("main")).toBe(true);

  // 6. 直接唤起后同一工具快捷键收起，再用主快捷键回到搜索。
  await invoke(page, "window_hide");
  await shortcut();
  await ready();
  await shortcut();
  await expect.poll(() => visible("main")).toBe(false);
  await mainShortcut();
  await expect(searchBox).toBeVisible();

  // 已有搜索来路的剪贴板最小化后，由插件快捷键重新唤起，ESC 应直接隐藏。
  await invoke(page, "plugins_run", {
    request: { commandId: "com.sol.clipboard:history" },
  });
  await ready();
  await invoke(page, "window_control", { target: "main", action: "minimize" });
  await expect.poll(() => minimized("main")).toBe(true);
  await shortcut();
  await ready();
  await expect.poll(() => minimized("main")).toBe(false);
  await content()!.keyboard.press("Escape");
  await expect.poll(() => visible("main")).toBe(false);
  await mainShortcut();
  await expect(searchBox).toBeVisible();

  // 分离设置作为来路：快捷键打开展开插件后 ESC 回到分离设置；分离设置 ESC 最小化。
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  const created = native.browser.contexts()[0]!.waitForEvent("page");
  await page.getByRole("button", { name: "分离窗口", exact: true }).click();
  const settings = await created;
  await expect(settings.getByRole("navigation", { name: "设置", exact: true })).toBeVisible();
  await expect.poll(() => visible("main")).toBe(false);
  await shortcut();
  await ready();
  await content()!.keyboard.press("Escape");
  await expect.poll(() => visible("main")).toBe(false);
  await expect.poll(() => visible("settings")).toBe(true);
  await settings.keyboard.press("Escape");
  await expect.poll(() => minimized("settings")).toBe(true);

  const latest = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: {
      value: { ...latest.value, quickActions: [] },
      expectedRevision: latest.revision,
    },
  });
});
