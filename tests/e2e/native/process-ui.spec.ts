import { cp, mkdir } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, invoke, test, type NativeSession } from "../support/native-host";

const fixture = fileURLToPath(new URL("../../../plugins/kill/", import.meta.url));
const pluginId = "com.sol.kill";
const permissions = ["process:list", "process:terminate", "clipboard:write", "icons:read"];

async function install(page: Page, native: NativeSession) {
  const path = join(native.root, "kill-package");
  await mkdir(path);
  for (const name of ["dist", "public", "sol.plugin.json"])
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

test("进程列宽对齐，选中与悬停背景有留白和圆角", async ({ page, native }) => {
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
  const dividers = await view.evaluate(() => {
    const borders = [...document.querySelectorAll("tbody tr")].map(
      (row) => getComputedStyle(row).borderBottomWidth,
    );
    const header = getComputedStyle(document.querySelector("thead tr")!);
    return { body: [...new Set(borders)], header: parseFloat(header.borderBottomWidth) };
  });
  expect(dividers.body).toEqual(["0px"]);
  expect(dividers.header).toBeGreaterThan(0);
  const selected = view.locator('tbody tr[data-state="selected"]');
  const hovered = view.locator('tbody tr:not([data-state="selected"])').first();
  for (const row of [selected, hovered]) {
    const readStyle = () =>
      row.locator("td:first-child").evaluate((node) => {
        const background = getComputedStyle(node, "::before");
        return [
          background.left,
          background.right,
          background.borderRadius,
          background.backgroundColor,
        ];
      });
    await expect
      .poll(async () => {
        // 自动刷新会重新排序进程行，每轮先重新悬停，避免鼠标落在被换走的旧行位置。
        if (row === hovered) await hovered.hover();
        return (await readStyle())[3];
      })
      .not.toBe("rgba(0, 0, 0, 0)");
    const style = await readStyle();
    expect(style.slice(0, 2)).toEqual(["8px", "8px"]);
    expect(parseFloat(style[2]!)).toBeGreaterThan(0);
    expect(style[3]).not.toBe("rgba(0, 0, 0, 0)");
  }
});

test("进程列表首尾及上下键滚动保留间距", async ({ page, native }) => {
  await install(page, native);
  const view = await open(page, native);
  const viewport = view.locator('[data-slot="scroll-area-viewport"]').filter({
    has: view.locator("tbody"),
  });
  await viewport.evaluate((node) => (node.style.maxHeight = "128px"));
  const rows = view.locator("tbody tr");
  const gap = (index: number, edge: "top" | "bottom") =>
    rows.nth(index).evaluate((node, edge) => {
      const frame = node.closest('[data-slot="scroll-area-viewport"]')!.getBoundingClientRect();
      const row = node.getBoundingClientRect();
      return edge === "top" ? row.top - frame.top : frame.bottom - row.bottom;
    }, edge);
  expect(await gap(0, "top")).toBeGreaterThanOrEqual(7);

  const search = page.getByPlaceholder(/^输入进程名或端口/);
  for (let index = 0; index < 5; index += 1) await search.press("ArrowDown");
  await expect(rows.nth(5)).toHaveAttribute("data-state", "selected");
  expect(await gap(5, "bottom")).toBeGreaterThanOrEqual(7);
  for (let index = 0; index < 4; index += 1) await search.press("ArrowUp");
  await expect(rows.nth(1)).toHaveAttribute("data-state", "selected");
  expect(await gap(1, "top")).toBeGreaterThanOrEqual(7);

  await viewport.evaluate((node) => (node.scrollTop = node.scrollHeight));
  expect(await gap(-1, "bottom")).toBeGreaterThanOrEqual(7);
});
