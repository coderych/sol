import { cp, readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import type { ClipboardSnapshot, InvocationContext, PathGrant } from "@sol/core";
import { test, expect, invoke, powershell } from "../support/native-host";
import { searchInput, searchResults } from "../support/ui";

const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const icon = fileURLToPath(
  new URL("../../../apps/desktop/src-tauri/icons/Square30x30Logo.png", import.meta.url),
);
const commandId = "com.sol.test-toolbox:inspect";
type Reply = { ok: boolean; result?: unknown; error?: { code: string } };
let sequence = 0;
function call(view: Page, method: string, params: object = {}, invocationId?: string) {
  return invoke<Reply>(view, "plugin_bridge", {
    request: { requestId: `input-${++sequence}`, method, params, invocationId },
  });
}
async function context(view: Page): Promise<InvocationContext> {
  await expect(view.locator("pre")).toContainText("invocationId");
  return JSON.parse(await view.locator("pre").innerText());
}
async function bytes(view: Page, assetId: string): Promise<number[]> {
  return view.evaluate(async (assetId) => {
    const bridge = (
      globalThis as typeof globalThis & {
        __SOL_TRANSPORT__: {
          invokeBinary(
            request: unknown,
            bytes: Uint8Array,
          ): Promise<{ ok: boolean; result: Uint8Array }>;
        };
      }
    ).__SOL_TRANSPORT__;
    const reply = await bridge.invokeBinary(
      { requestId: crypto.randomUUID(), method: "assets.read", params: { assetId } },
      new Uint8Array(),
    );
    if (!reply.ok) throw new Error("asset read failed");
    return Array.from(reply.result);
  }, assetId);
}

test.describe("真实输入转授", () => {
  test.use({ preserveClipboard: true });

  test("图片胶囊传入实际资产，缓存释放、失败替换与 retain 保持隔离", async ({ page, native }) => {
    const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: fixture });
    await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
    powershell(`Set-Clipboard -Path '${icon.replaceAll("'", "''")}'`);
    const snapshot = await invoke<ClipboardSnapshot>(page, "clipboard_read");
    expect(snapshot.imageToken).toBeTruthy();
    await searchInput(page).focus();
    await searchInput(page).press("Control+V");
    await expect(searchResults(page).getByRole("option", { name: /查看输入/ })).toBeVisible();
    await searchResults(page)
      .getByRole("option", { name: /查看输入/ })
      .click();
    await expect
      .poll(() =>
        native.browser
          .contexts()[0]!
          .pages()
          .some((page) => page.url().includes("com.sol.test-toolbox/dist/index.html")),
      )
      .toBe(true);
    const view = native.browser
      .contexts()[0]!
      .pages()
      .find((page) => page.url().includes("com.sol.test-toolbox/dist/index.html"))!;
    const first = await context(view);
    expect(first.input).toMatchObject({
      kind: "image",
      width: 30,
      height: 30,
      mimeType: "image/png",
    });
    if (first.input?.kind !== "image") throw new Error("missing image input");
    const assetId = first.input.assetId;
    expect(await bytes(view, assetId)).toEqual(Array.from(await readFile(icon)));
    powershell("Set-Clipboard -Value 'next clipboard'");
    await invoke(page, "clipboard_read");
    await invoke(page, "release_cached_asset", { path: snapshot.imagePath });
    expect(
      await readFile(snapshot.imagePath!).then(
        () => true,
        () => false,
      ),
    ).toBe(false);
    expect(await bytes(view, assetId)).toEqual(Array.from(await readFile(icon)));
    await expect(
      invoke(page, "plugins_run", {
        request: { commandId, input: { kind: "image", pathToken: "not-granted" } },
      }),
    ).rejects.toMatchObject({ code: "PERMISSION_DENIED" });
    expect((await context(view)).invocationId).toBe(first.invocationId);
    await expect(
      invoke(page, "plugins_run", {
        request: {
          commandId,
          input: { kind: "image", assetId, mimeType: "image/png", width: 30, height: 30 },
        },
      }),
    ).rejects.toMatchObject({ code: "INVALID_ARGUMENT" });
    expect(await call(view, "assets.retain", { assetId })).toMatchObject({ ok: true });
    await invoke(page, "plugins_run", { request: { commandId, query: "replace image" } });
    await expect(view.locator("pre")).toContainText("replace image");
    expect(await bytes(view, assetId)).toEqual(Array.from(await readFile(icon)));
    await call(view, "assets.release", { assetId });
    expect(await call(view, "assets.info", { assetId })).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    expect(
      await readFile(join(native.root, "assets", assetId)).then(
        () => true,
        () => false,
      ),
    ).toBe(false);
  });

  test("文件输入重签会话令牌，只读范围、失败替换和旧令牌失效有效", async ({ page, native }) => {
    const root = join(native.root, "input-plugin");
    await cp(fixture, root, { recursive: true });
    const manifest = JSON.parse(await readFile(join(root, "sol.plugin.json"), "utf8"));
    manifest.permissions = ["files:read", "files:write"];
    await writeFile(join(root, "sol.plugin.json"), JSON.stringify(manifest));
    const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path: root });
    await invoke(page, "plugins_install", {
      token: draft.token,
      permissions: manifest.permissions,
    });
    const file = join(native.root, "input.txt");
    await writeFile(file, "user input");
    const grants = await invoke<PathGrant[]>(page, "paths_inspect", {
      paths: [file, native.files],
    });
    const items = grants.map((grant, index) => ({
      kind: index === 0 ? "file" : "folder",
      pathToken: grant.token,
      name: "untrusted name",
      displayPath: "untrusted path",
      availability: "available",
    }));
    await invoke(page, "plugins_run", { request: { commandId, input: { kind: "paths", items } } });
    const view = native.browser
      .contexts()[0]!
      .pages()
      .find((page) => page.url().includes("com.sol.test-toolbox/dist/index.html"))!;
    const first = await context(view);
    if (first.input?.kind !== "paths") throw new Error("missing path input");
    const fileToken = first.input.items[0]!.pathToken;
    expect(fileToken).not.toBe(grants[0]!.token);
    expect(first.input.items[0]).toMatchObject({
      name: "input.txt",
      displayPath: file,
      kind: "file",
    });
    const read = (pathToken: string, relativePath = "") =>
      call(view, "files.readText", { pathToken, relativePath }, first.invocationId);
    expect(await read(fileToken)).toMatchObject({ ok: true, result: "user input" });
    expect(await read(grants[0]!.token!)).toMatchObject({
      ok: false,
      error: { code: "PERMISSION_DENIED" },
    });
    expect(await read(fileToken, "../other.txt")).toMatchObject({ ok: false });
    expect(
      await call(
        view,
        "files.writeText",
        { pathToken: fileToken, relativePath: "", text: "overwrite", overwrite: true },
        first.invocationId,
      ),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    await expect(
      invoke(page, "plugins_run", {
        request: {
          commandId,
          input: { kind: "paths", items: [items[0], { ...items[1], pathToken: "missing" }] },
        },
      }),
    ).rejects.toMatchObject({ code: "PERMISSION_DENIED" });
    expect((await context(view)).invocationId).toBe(first.invocationId);
    expect(await read(fileToken)).toMatchObject({ ok: true, result: "user input" });
    const next = await invoke<{ invocationId: string }>(page, "plugins_run", {
      request: { commandId, query: "replace paths" },
    });
    expect(
      await call(
        view,
        "files.readText",
        { pathToken: fileToken, relativePath: "" },
        next.invocationId,
      ),
    ).toMatchObject({ ok: false, error: { code: "PERMISSION_DENIED" } });
    expect(await readFile(file, "utf8")).toBe("user input");
  });
});
