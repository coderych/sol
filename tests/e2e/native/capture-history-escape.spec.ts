import { createHash, randomUUID } from "node:crypto";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { expect, invoke, nativeSettings, test } from "../support/native-host";
import { redGif } from "../support/recording-assets";

for (const [directory, pluginId] of [
  ["screenshot", "com.sol.screenshot"],
  ["screen-recorder", "com.sol.screen-recorder"],
] as const) {
  test(`${pluginId} 历史页面 Esc 返回搜索`, async ({ page, native }) => {
    const source = fileURLToPath(new URL(`../../../plugins/${directory}/`, import.meta.url));
    const path = join(native.root, directory);
    await mkdir(path);
    for (const name of ["sol.plugin.json", "dist", "public"])
      await cp(join(source, name), join(path, name), { recursive: true });
    const manifest = JSON.parse(await readFile(join(path, "sol.plugin.json"), "utf8"));
    const prepared = await invoke<{ token: string }>(page, "plugins_prepare", { path });
    await invoke(page, "plugins_install", {
      token: prepared.token,
      permissions: manifest.permissions,
    });
    const settings = await nativeSettings(page);
    await invoke(page, "settings_save", {
      request: {
        expectedRevision: settings.revision,
        value: { ...settings.value, pluginReturnSeconds: -1 },
      },
    });
    const db = new DatabaseSync(join(native.root, "sol.db"));
    if (directory === "screenshot") {
      db.prepare("INSERT INTO plugin_storage(plugin_id,key,value_json) VALUES(?,?,?)").run(
        pluginId,
        "screenshot_history",
        JSON.stringify([
          { id: "test", width: 32, height: 24, byteSize: 100, createdAt: Date.now() },
        ]),
      );
    } else {
      const taskId = `record-task-${randomUUID()}`;
      const assetId = `asset-${randomUUID()}`;
      const bytes = redGif();
      await mkdir(join(native.root, "assets"), { recursive: true });
      await writeFile(join(native.root, "assets", assetId), bytes);
      db.prepare("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?,?)").run(
        assetId,
        pluginId,
        assetId,
        "image/gif",
        bytes.length,
        createHash("sha256").update(bytes).digest("hex"),
        Date.now(),
        32,
        24,
      );
      const snapshot = {
        taskId,
        state: "completed",
        elapsedMs: 100,
        byteSize: bytes.length,
        format: "gif",
        resultAssetId: assetId,
        systemAudio: { enabled: false, volume: 1 },
        microphone: { enabled: false, volume: 1 },
      };
      db.prepare("INSERT INTO recording_task VALUES(?,?,?,?,?,?,?)").run(
        taskId,
        pluginId,
        "completed",
        1,
        assetId,
        JSON.stringify(snapshot),
        Date.now(),
      );
    }
    db.close();
    const host = directory === "screen-recorder" ? await native.restart() : page;
    const session = await invoke<{ sessionId: string }>(host, "plugins_run", {
      request: { commandId: `${pluginId}:history`, query: "" },
    });
    const pages = () => native.browser.contexts()[0]!.pages();
    await expect
      .poll(() => pages().some((p) => p.url().includes(`${pluginId}/dist/index.html`)))
      .toBe(true);
    const view = pages()
      .filter((p) => p.url().includes(`${pluginId}/dist/index.html`))
      .at(-1)!;
    await expect(view.locator("body")).toContainText("共 1 项");
    await view.locator(".grid button").first().click({ timeout: 8000 });
    const back = view.getByTitle("返回列表 (Esc)");
    await expect(back).toBeVisible();
    await invoke(host, "plugin_control", { sessionId: session.sessionId, action: "detach" });
    await expect
      .poll(() => pages().some((p) => p.url().includes(`sessionId=${session.sessionId}`)))
      .toBe(true);
    const shell = pages().find((p) => p.url().includes(`sessionId=${session.sessionId}`))!;
    await expect
      .poll(() => invoke(shell, "plugin_session", { sessionId: session.sessionId }))
      .toMatchObject({ presentation: "detached", attachable: true });
    await expect(back).toBeVisible();
    await view.keyboard.press("Escape");
    await expect(back).toBeHidden();
    await expect(view.locator(".grid button").first()).toBeVisible();
    await view.locator(".grid button").first().click();
    await expect(back).toBeVisible();
    await invoke(shell, "plugin_control", { sessionId: session.sessionId, action: "attach" }).catch(
      (error) => {
        if (!shell.isClosed()) throw error;
      },
    );
    await expect
      .poll(() => invoke(host, "plugin_session", { sessionId: session.sessionId }))
      .toMatchObject({ presentation: "embedded", detachable: true });
    await expect(back).toBeVisible();
    await view.keyboard.press("Escape");
    await expect(back).toBeHidden();
    await expect.poll(() => invoke(host, "plugin:window|is_visible", { label: "main" })).toBe(true);
    await view.keyboard.press("Escape");
    await expect(host.getByRole("combobox", { name: "搜索应用", exact: true })).toBeVisible();
    await expect.poll(() => invoke(host, "plugin:window|is_visible", { label: "main" })).toBe(true);
    const current = await nativeSettings(host);
    await invoke(host, "settings_save", {
      request: {
        expectedRevision: current.revision,
        value: { ...current.value, pluginReturnSeconds: 0 },
      },
    });
    await invoke(host, "plugins_run", { request: { commandId: `${pluginId}:history`, query: "" } });
    await expect(view.locator(".grid button").first()).toBeVisible();
    await view.keyboard.press("Escape");
    await expect
      .poll(() => invoke(host, "plugin:window|is_visible", { label: "main" }))
      .toBe(false);
  });
}
