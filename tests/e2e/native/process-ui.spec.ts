import { cp, mkdir } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/kill/", import.meta.url));
const pluginId = "com.sol.kill";
const permissions = [
  "process:list",
  "process:terminate",
  "clipboard:write",
  "icons:read",
  "notifications:show",
];

async function install(page: Page, native: NativeSession) {
  const path = join(native.root, "kill-package");
  await mkdir(path);
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(path, name), { recursive: true });
  const draft = await invoke<{ token: string }>(page, "plugins_prepare", { path });
  await invoke(page, "plugins_install", { token: draft.token, permissions });
}

async function open(page: Page, native: NativeSession) {
  await invoke(page, "plugins_run", { request: { commandId: `${pluginId}:processes` } });
  const pages = () => native.browser.contexts()[0]!.pages();
  await expect
    .poll(() => pages().map((view) => view.url()))
    .toContainEqual(expect.stringContaining(`${pluginId}/dist/index.html`));
  const view = pages().find((candidate) =>
    candidate.url().includes(`${pluginId}/dist/index.html`),
  )!;
  await expect(view.locator("tbody tr").first()).toBeVisible();
  return view;
}

test("进程表头与表体列宽一致", async ({ page, native }) => {
  await install(page, native);
  const view = await open(page, native);
  const widths = await view.evaluate(() => {
    const measure = (cells: NodeListOf<Element>) =>
      [...cells].map((cell) => Math.round(cell.getBoundingClientRect().width));
    return {
      header: measure(document.querySelectorAll("thead th")),
      row: measure(document.querySelectorAll("tbody tr:first-child td")),
    };
  });
  expect(widths.header).toHaveLength(6);
  expect(widths.header).toEqual(widths.row);
});
