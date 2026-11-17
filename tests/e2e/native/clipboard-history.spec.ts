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
} from "@sol/core";
import { expect, invoke, nativeSettings, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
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
  for (const name of ["sol.plugin.json", "dist", "assets"])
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
  const { invocationId } = await invoke<{ invocationId: string }>(page, "plugins_run", {
    request: { commandId: `${pluginId}:inspect`, query: `clipboard test ${++sequence}` },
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
  await expect(view.locator("pre")).toContainText(invocationId);
  return { view, invocationId };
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
      expect(await ok(view, invocationId, "host.getInfo")).toMatchObject({ apiVersion: 1 });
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
    expect((await history(view, invocationId)).items).toEqual([]);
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

test("SDK 读取不新增历史，变更事件不携带内容；目标关闭后保留手动粘贴格式", async ({
  page,
  native,
}) => {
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
  expect((await history(view, invocationId)).items).toEqual([]);
  await set(native, { text: "manual paste", html: "<b>manual paste</b>" });
  const item = await ready(view, invocationId, "manual paste");
  expect((await history(view, invocationId)).items.map((item) => item.id)).toEqual([item.id]);
  const events = await view.evaluate(
    () =>
      (globalThis as unknown as { __clipboardHistoryEvents: unknown[] }).__clipboardHistoryEvents,
  );
  expect(events.length).toBeGreaterThan(0);
  expect(events.every((event) => JSON.stringify(event) === "{}")).toBe(true);
  const stop = await target(native);
  const currentCall = await open(page, native);
  await stop();
  const result = await ok<PasteResult>(
    currentCall.view,
    currentCall.invocationId,
    "clipboard.paste",
    {
      itemId: item.id,
    },
  );
  expect(result, result.reason).toMatchObject({
    pasted: false,
    clipboardRestored: true,
    reason: expect.stringContaining("请手动粘贴"),
  });
  expect(await current()).toMatchObject({
    text: "manual paste",
    html: expect.stringContaining("<b>manual paste</b>"),
  });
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

test("真实富文本采集、分页和固定；自写不新增历史，重启保持内容", async ({ page, native }) => {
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
  expect(first.items[0]!.id).toBe(rich.id);
  expect(first.nextCursor).toBeTruthy();
  const second = await history(view, invocationId, { limit: 1, cursor: first.nextCursor });
  expect(second.items[0]!.preview).toBe("second clipboard");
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
  expect(item!.content.primary).toMatchObject({ kind: "image", width: 30, height: 30 });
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
