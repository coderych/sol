import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import { OFFICIAL_SOURCE_ID } from "@sol/core";
import type {
  PluginInstallDraft,
  PluginMarketSnapshot,
  PluginMarketSource,
  PluginSummary,
} from "@sol/core";
import { test, expect, invoke, nativeSettings } from "../support/native-host";
import { pluginManifest } from "../support/plugin-manifest";

const execute = promisify(execFile);
const fixture = fileURLToPath(new URL("../../fixtures/test-toolbox/", import.meta.url));
const packScript = fileURLToPath(new URL("../../fixtures/market-package.ps1", import.meta.url));
const pluginId = "com.sol.test-toolbox";
const OFFICIAL_PLUGIN_IDS = [
  "com.sol.clipboard",
  "com.sol.ip",
  "com.sol.kill",
  "com.sol.sdk-demo",
  "com.sol.search",
  "com.sol.translate",
];
type IndexEntry = {
  id: string;
  version: string;
  engines: { sol: string };
  url: string;
  sha256: string;
  name?: string;
};
async function packageEntry(
  root: string,
  version: string,
  id = pluginId,
  name = "市场验收插件",
): Promise<IndexEntry> {
  const directory = join(root, "build-" + id + "-" + version);
  await mkdir(directory, { recursive: true });
  for (const name of ["dist", "assets", "sol.plugin.json"])
    await cp(join(fixture, name), join(directory, name), { recursive: true });
  const manifest = JSON.parse(await readFile(join(directory, "sol.plugin.json"), "utf8"));
  manifest.version = version;
  manifest.id = id;
  await writeFile(join(directory, "sol.plugin.json"), JSON.stringify(manifest));
  const url = `releases/${id}/${version}.zip`;
  const archive = join(root, url);
  await mkdir(join(root, "releases", id), { recursive: true });
  await execute("powershell.exe", ["-NoProfile", "-File", packScript, directory, archive], {
    windowsHide: true,
    timeout: 15_000,
  });
  return {
    id,
    version,
    engines: { sol: "^0.1.0" },
    url,
    sha256: createHash("sha256")
      .update(await readFile(archive))
      .digest("hex"),
    name,
  };
}
async function index(root: string, plugins: IndexEntry[]): Promise<void> {
  await mkdir(root, { recursive: true });
  // 硬切后的索引只有 plugins/directories，不再写 schemaVersion。
  await writeFile(join(root, "index.json"), JSON.stringify({ plugins }));
}
async function sources(page: Page, pluginSources: PluginMarketSource[]): Promise<void> {
  const before = await nativeSettings(page);
  await invoke(page, "settings_save", {
    request: { value: { ...before.value, pluginSources }, expectedRevision: before.revision },
  });
}
const market = (page: Page, refresh = true) =>
  invoke<PluginMarketSnapshot>(page, "plugins_market", { refresh });
const prepare = (page: Page, offerId: string) =>
  invoke<PluginInstallDraft>(page, "plugins_market_prepare", { offerId });
function local(id: string, root: string): PluginMarketSource {
  return { id, name: id, kind: "directory", url: root, enabled: true };
}

test("本地与 HTTP 市场聚合全部版本，来源失败隔离、禁用零请求、相对包下载与摘要校验有效", async ({
  page,
  native,
}) => {
  const root = join(native.root, "market");
  const first = await packageEntry(root, "1.9.0");
  const second = await packageEntry(root, "1.10.0");
  await index(root, [first]);
  const legacy = join(native.root, "legacy-market");
  await mkdir(legacy, { recursive: true });
  await writeFile(
    join(legacy, "index.json"),
    JSON.stringify({ schemaVersion: 1, plugins: [first] }),
  );
  const requests: string[] = [];
  const server = createServer(async (request, response) => {
    requests.push(request.url!);
    if (request.url === "/market/index.json")
      response.end(JSON.stringify({ plugins: [{ ...second, url: "redirect.zip" }] }));
    else if (request.url === "/market/redirect.zip")
      response.writeHead(302, { Location: `/market/${second.url}` }).end();
    else if (request.url === "/loop") response.writeHead(302, { Location: "/loop" }).end();
    else if (request.url === "/large")
      response.writeHead(200, { "Content-Length": "4194305" }).end("x");
    else if (request.url === `/market/${second.url}`)
      response.end(await readFile(join(root, second.url)));
    else if (request.url === "/bad") response.end("invalid-json");
    else response.writeHead(404).end();
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("HTTP fixture missing address");
  const base = `http://127.0.0.1:${address.port}`;
  try {
    await sources(page, [
      { ...local("index", join(root, "index.json")), kind: "index" },
      { ...local("http", base + "/market"), kind: "directory" },
      { ...local("bad", base + "/bad"), kind: "index" },
      { ...local("loop", base + "/loop"), kind: "index" },
      { ...local("large", base + "/large"), kind: "index" },
      { ...local("legacy", join(legacy, "index.json")), kind: "index" },
      { ...local("disabled", base + "/disabled"), enabled: false },
    ]);
    const snapshot = await market(page);
    expect(snapshot.plugins).toHaveLength(1);
    expect(snapshot.plugins[0]).toMatchObject({
      id: pluginId,
      version: "1.10.0",
      offers: [
        { sourceId: "http", version: "1.10.0" },
        { sourceId: "index", version: "1.9.0" },
      ],
    });
    expect(snapshot.sources.find((source) => source.sourceId === "bad")?.error?.code).toBe(
      "INVALID_ARGUMENT",
    );
    // 硬切后的索引不接受旧 schemaVersion；带旧字段的索引整体无效。
    expect(snapshot.sources.find((source) => source.sourceId === "legacy")?.error).toMatchObject({
      code: "INVALID_ARGUMENT",
      message: "市场索引无效",
    });
    expect(snapshot.sources.find((source) => source.sourceId === "loop")?.error?.code).toBe(
      "NETWORK_ERROR",
    );
    expect(snapshot.sources.find((source) => source.sourceId === "large")?.error?.code).toBe(
      "QUOTA_EXCEEDED",
    );
    expect(snapshot.sources.find((source) => source.sourceId === "disabled")).toMatchObject({
      refreshedAt: null,
      error: null,
    });
    expect(requests).not.toContainEqual(expect.stringContaining("disabled"));
    const draft = await prepare(page, snapshot.plugins[0]!.offers[0]!.offerId);
    expect(draft).toMatchObject({
      id: pluginId,
      version: "1.10.0",
      digest: second.sha256,
      source: { id: "http" },
    });
    await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
    expect(requests).toContain(`/market/${second.url}`);
    server.closeAllConnections();
    await new Promise<void>((resolve, reject) =>
      server.close((error) => (error ? reject(error) : resolve())),
    );
    expect(
      (await market(page)).sources.find((source) => source.sourceId === "http")?.error?.code,
    ).toBe("NETWORK_ERROR");
    const host = await native.restart();
    expect(
      (await invoke<PluginSummary[]>(host, "plugins_list")).find(
        (plugin) => plugin.id === pluginId,
      ),
    ).toMatchObject({ version: "1.10.0", source: "http", enabled: true });
    await expect(
      invoke(host, "plugins_run", {
        request: { commandId: pluginId + ":inspect", query: "offline" },
      }),
    ).resolves.toMatchObject({ type: "ui" });
  } finally {
    if (server.listening) {
      server.closeAllConnections();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  }
});

test("市场拒绝错误摘要、包身份、陈旧来源草稿与跨来源替换，原来源更新后重启保留绑定", async ({
  page,
  native,
}) => {
  const root = join(native.root, "market");
  const first = await packageEntry(root, "1.0.0");
  const second = await packageEntry(root, "2.0.0");
  const original = local("original", root);
  await sources(page, [original]);
  for (const entry of [
    { ...first, sha256: "0".repeat(64) },
    { ...first, version: "1.0.1" },
    { ...first, id: "org.sol.wrong" },
  ]) {
    await index(root, [entry]);
    const snapshot = await market(page);
    await expect(prepare(page, snapshot.plugins[0]!.offers[0]!.offerId)).rejects.toMatchObject({
      code: "CONFLICT",
    });
  }
  await index(root, [first]);
  let snapshot = await market(page);
  const stale = await prepare(page, snapshot.plugins[0]!.offers[0]!.offerId);
  await sources(page, [{ ...original, enabled: false }]);
  await expect(
    invoke(page, "plugins_install", { token: stale.token, permissions: [] }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  expect((await market(page, false)).plugins).toEqual([]);
  await expect(prepare(page, snapshot.plugins[0]!.offers[0]!.offerId)).rejects.toMatchObject({
    code: "CONFLICT",
  });
  await sources(page, [original]);
  snapshot = await market(page);
  const firstDraft = await prepare(page, snapshot.plugins[0]!.offers[0]!.offerId);
  await invoke(page, "plugins_install", { token: firstDraft.token, permissions: [] });
  const other = join(native.root, "other-market");
  const third = await packageEntry(root, "3.0.0");
  await index(other, [{ ...third, url: join(root, third.url) }]);
  await index(root, [second]);
  await sources(page, [original, local("other", other)]);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "插件测试工具箱", exact: true }).click();
  await expect(page.getByText("1.0.0 · original", { exact: false }).first()).toBeVisible();
  snapshot = await market(page, false);
  await expect(
    prepare(page, snapshot.plugins[0]!.offers.find((offer) => offer.sourceId === "other")!.offerId),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  await expect(
    invoke(page, "plugins_prepare", { path: join(root, "build-" + pluginId + "-2.0.0") }),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  const update = await prepare(
    page,
    snapshot.plugins[0]!.offers.find((offer) => offer.sourceId === "original")!.offerId,
  );
  await invoke(page, "plugins_install", { token: update.token, permissions: [] });
  const host = await native.restart();
  expect(
    (await invoke<PluginSummary[]>(host, "plugins_list")).find((plugin) => plugin.id === pluginId),
  ).toMatchObject({ version: "2.0.0", source: "original" });
  // 来源绑定跨重启保持：其它来源的同名插件不能接管健康记录。
  snapshot = await market(host);
  await expect(
    prepare(host, snapshot.plugins[0]!.offers.find((offer) => offer.sourceId === "other")!.offerId),
  ).rejects.toMatchObject({ code: "CONFLICT" });
  await native.terminate();
  await writeFile(
    join(native.root, "plugins", pluginId, "2.0.0", "sol.plugin.json"),
    "invalid-manifest",
  );
  const damaged = await native.restart();
  // 损坏清单保留为加载失败行：仍可见但禁用，不进入指令索引也不能运行。
  const broken = (await invoke<PluginSummary[]>(damaged, "plugins_list")).find(
    (plugin) => plugin.id === pluginId,
  )!;
  expect(broken).toMatchObject({
    version: "2.0.0",
    enabled: false,
    commands: [],
    broken: { code: "INVALID_ARGUMENT", installedVersion: "2.0.0" },
  });
  expect(
    (await invoke<{ pluginId: string }[]>(damaged, "plugins_commands")).some(
      (command) => command.pluginId === pluginId,
    ),
  ).toBe(false);
  await expect(
    invoke(damaged, "plugins_run", {
      request: { commandId: pluginId + ":inspect", query: "damaged" },
    }),
  ).rejects.toMatchObject({ code: "NOT_FOUND" });
  // 加载失败行允许从任意来源重装兼容版本，便于从损坏状态恢复。
  snapshot = await market(damaged);
  const reinstall = await prepare(
    damaged,
    snapshot.plugins[0]!.offers.find((offer) => offer.sourceId === "other")!.offerId,
  );
  expect(reinstall).toMatchObject({ id: pluginId, version: "3.0.0", source: { id: "other" } });
  await invoke(damaged, "plugins_discard", { token: reinstall.token });
});

test("更新保留旧版本目录，可切换回旧版本", async ({ page, native }) => {
  const root = join(native.root, "retained");
  const first = await packageEntry(root, "1.0.0");
  const second = await packageEntry(root, "2.0.0");
  await index(root, [first, second]);
  await sources(page, [local("retained", root)]);
  const offer = async (version: string) => {
    const snapshot = await market(page);
    return snapshot.plugins[0]!.offers.find((entry) => entry.version === version)!.offerId;
  };
  const install = await prepare(page, await offer("1.0.0"));
  await invoke(page, "plugins_install", { token: install.token, permissions: [] });
  const update = await prepare(page, await offer("2.0.0"));
  await invoke(page, "plugins_install", { token: update.token, permissions: [] });
  expect((await readdir(join(native.root, "plugins", pluginId))).sort()).toEqual([
    "1.0.0",
    "2.0.0",
  ]);
  const downgrade = await prepare(page, await offer("1.0.0"));
  await invoke(page, "plugins_install", { token: downgrade.token, permissions: [] });
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId),
  ).toMatchObject({ version: "1.0.0" });
  const reinstall = await prepare(page, await offer("1.0.0"));
  await invoke(page, "plugins_install", { token: reinstall.token, permissions: [] });
  expect(
    (await invoke<PluginSummary[]>(page, "plugins_list")).find((plugin) => plugin.id === pluginId),
  ).toMatchObject({ version: "1.0.0" });
  expect((await readdir(join(native.root, "plugins", pluginId))).sort()).toEqual([
    "1.0.0",
    "2.0.0",
  ]);
});

test("官方市场快照包含全部 6 个插件，无 schemaVersion 索引可刷新", async ({ page }) => {
  const snapshot = await market(page);
  expect(snapshot.plugins.map((plugin) => plugin.id).sort()).toEqual(
    [...OFFICIAL_PLUGIN_IDS].sort(),
  );
  expect(snapshot.sources.find((source) => source.sourceId === OFFICIAL_SOURCE_ID)).toMatchObject({
    error: null,
  });
  expect(
    snapshot.sources.find((source) => source.sourceId === OFFICIAL_SOURCE_ID)?.refreshedAt,
  ).not.toBeNull();
  for (const plugin of snapshot.plugins) expect(plugin.offers).not.toHaveLength(0);
});

test("安装预览返回可调用指令的名称", async ({ page }) => {
  const snapshot = await market(page);
  const demo = snapshot.plugins.find((plugin) => plugin.id === "com.sol.sdk-demo")!;
  expect(demo.icon).toMatch(/^data:image\//);
  const draft = await prepare(page, demo.offers[0]!.offerId);
  expect(draft.commands).toContainEqual({
    id: "com.sol.sdk-demo:child",
    name: "SDK 子调用演示",
  });
  await invoke(page, "plugins_discard", { token: draft.token });
});

test("Git 市场浅拉取 HEAD、分支与标签，刷新 reset 并清除未跟踪缓存", async ({ page, native }) => {
  const repository = join(native.root, "repository");
  const first = await packageEntry(repository, "1.0.0");
  await index(repository, [first]);
  const git = (...args: string[]) =>
    execute(
      "git",
      ["-c", "user.name=Sol test", "-c", "user.email=sol-test@example.invalid", ...args],
      { cwd: repository, windowsHide: true, timeout: 15_000 },
    );
  await git("init", "-b", "main");
  await git("add", "index.json", "releases");
  await git("commit", "-m", "first");
  await git("tag", "stable");
  const source: PluginMarketSource = { ...local("git", repository), kind: "git" };
  await sources(page, [source]);
  expect((await market(page)).plugins[0]?.version).toBe("1.0.0");
  const second = await packageEntry(repository, "2.0.0");
  await index(repository, [second]);
  await git("add", "index.json", "releases");
  await git("commit", "-m", "second");
  expect((await market(page)).plugins[0]?.version).toBe("2.0.0");
  const cache = join(native.root, "cache", "git-market");
  const folders = await readdir(cache);
  await writeFile(join(cache, folders[0]!, "untracked.json"), "stale");
  await market(page);
  expect(await readdir(join(cache, folders[0]!))).not.toContain("untracked.json");
  await sources(page, [{ ...source, reference: "stable" }]);
  let snapshot = await market(page);
  expect(snapshot.plugins[0]?.version).toBe("1.0.0");
  const draft = await prepare(page, snapshot.plugins[0]!.offers[0]!.offerId);
  expect(draft.digest).toBe(first.sha256);
  await invoke(page, "plugins_discard", { token: draft.token });
  await sources(page, [{ ...source, reference: "main" }]);
  snapshot = await market(page);
  expect(snapshot.plugins[0]?.version).toBe("2.0.0");
  await sources(page, [{ ...source, reference: "missing-branch" }]);
  expect((await market(page)).sources[0]?.error?.code).toBe("NETWORK_ERROR");
});

test("Git 来源按仓库内子路径并发读取两个索引", async ({ page, native }) => {
  const repository = join(native.root, "repository-paths");
  const first = join(repository, "packages", "a");
  const second = join(repository, "packages", "b");
  const a = await packageEntry(first, "1.0.0", "org.sol.path-a", "子目录 A");
  await index(first, [a]);
  const b = await packageEntry(second, "1.0.0", "org.sol.path-b", "子目录 B");
  await index(second, [b]);
  const git = (...args: string[]) =>
    execute(
      "git",
      ["-c", "user.name=Sol test", "-c", "user.email=sol-test@example.invalid", ...args],
      { cwd: repository, windowsHide: true, timeout: 15_000 },
    );
  await git("init", "-b", "main");
  await git("add", "-A");
  await git("commit", "-m", "subdirectories");
  const base = { ...local("git-paths", repository), kind: "git" as const, reference: "main" };
  await sources(page, [
    { ...base, id: "git-a", path: "packages/a" },
    { ...base, id: "git-b", path: "packages/b" },
  ]);
  const snapshot = await market(page);
  expect(snapshot.plugins.map((plugin) => plugin.id).sort()).toEqual([
    "org.sol.path-a",
    "org.sol.path-b",
  ]);
  expect(
    snapshot.plugins.every(
      (plugin) =>
        plugin.offers[0]?.sourceId === (plugin.id === "org.sol.path-a" ? "git-a" : "git-b"),
    ),
  ).toBe(true);
});

test("市场页面即时保存来源、搜索和安装预览，插件页面不能访问管理命令", async ({ page, native }) => {
  const root = join(native.root, "market");
  const entry = await packageEntry(root, "1.0.0");
  await index(root, [entry]);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page.getByRole("button", { name: "管理插件源", exact: true }).click();
  await page.getByRole("button", { name: "添加来源", exact: true }).click();
  await page.getByRole("textbox", { name: "来源地址", exact: true }).fill(join(root, "index.json"));
  await page.getByRole("textbox", { name: "来源地址", exact: true }).press("Tab");
  await expect.poll(async () => (await nativeSettings(page)).value.pluginSources.length).toBe(2);
  await page
    .getByRole("region", { name: "插件源", exact: true })
    .getByRole("button", { name: "刷新市场", exact: true })
    .click();
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "市场验收插件", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "市场验收插件", exact: true, level: 2 }),
  ).toBeVisible();
  const search = page.getByPlaceholder("搜索插件", { exact: true });
  await search.fill("no-matching-plugin");
  await expect(
    page.getByRole("heading", { name: "市场验收插件", exact: true, level: 2 }),
  ).toHaveCount(0);
  await search.fill(pluginId);
  await expect(
    page.getByRole("heading", { name: "市场验收插件", exact: true, level: 2 }),
  ).toBeVisible();
  await page.getByRole("button", { name: "安装", exact: true }).click();
  await expect(page.getByText("SHA-256 " + entry.sha256, { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "安装并授权", exact: true }).click();
  await expect
    .poll(async () =>
      (await invoke<PluginSummary[]>(page, "plugins_list")).some(
        (plugin) => plugin.id === pluginId,
      ),
    )
    .toBe(true);
  await invoke(page, "plugins_run", {
    request: { commandId: pluginId + ":inspect", query: "market-acl" },
  });
  const views = () =>
    native.browser
      .contexts()[0]!
      .pages()
      .filter((view) => view.url().includes(pluginId + "/dist/index.html"));
  await expect.poll(() => views().length).toBe(1);
  await expect(invoke(views()[0]!, "plugins_market", { refresh: true })).rejects.toBeDefined();
  await expect(
    invoke(views()[0]!, "plugins_market_prepare", { offerId: "fake" }),
  ).rejects.toBeDefined();
});

test("市场常驻列表、插件详情和已安装功能使用真实清单，打开复用宿主调用", async ({
  page,
  native,
}) => {
  const root = join(native.root, "market-layout");
  const first = await packageEntry(root, "1.0.0");
  const second = await packageEntry(root, "1.0.0", "org.sol.layout-second", "第二个演示插件");
  await index(root, [first, second]);
  await sources(page, [local("layout", root)]);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  const list = page.getByRole("complementary", { name: "插件列表", exact: true });
  const rows = list.getByRole("button", { name: /市场验收插件|第二个演示插件/ });
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(1)).toBeInViewport();
  const a = await rows.nth(0).boundingBox();
  const b = await rows.nth(1).boundingBox();
  expect(Math.abs(a!.x - b!.x)).toBeLessThan(1);
  expect(Math.abs(a!.y - b!.y)).toBeGreaterThan(30);
  await page.screenshot({ path: test.info().outputPath("market-list.png") });
  await rows.filter({ hasText: "第二个演示插件" }).click();
  await expect(
    page.getByRole("heading", { name: "第二个演示插件", exact: true, level: 2 }),
  ).toBeVisible();
  await rows.filter({ hasText: "市场验收插件" }).click();
  await expect(rows).toHaveCount(2);
  await expect(page.getByRole("tab", { name: "版本与来源", exact: true })).toHaveCount(0);
  const version = page.getByRole("button", { name: "选择版本", exact: true });
  await expect(version).toHaveText("1.0.0");
  await version.click();
  const versions = page.getByRole("listbox", { name: "选择版本", exact: true });
  await expect(versions.getByRole("option")).toHaveCount(1);
  await versions.getByRole("option", { name: /^1\.0\.0/ }).click();
  await expect(versions).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "安装插件", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "安装", exact: true }).click();
  await page.getByRole("button", { name: "安装并授权", exact: true }).click();
  await page.getByRole("tab", { name: "指令", exact: true }).click();
  await expect(
    list
      .getByRole("region", { name: "已安装", exact: true })
      .getByRole("button", { name: "插件测试工具箱", exact: true }),
  ).toHaveAttribute("aria-current", "true");
  await expect(
    list
      .getByRole("region", { name: "可安装", exact: true })
      .getByRole("button", { name: "市场验收插件", exact: true }),
  ).toHaveCount(0);
  // 指令名与同值关键词标签会渲染两次，按指令行收窄避免歧义。
  const commandRow = (code: string) => page.locator(`[data-command-id="${pluginId}:${code}"]`);
  const copyRow = commandRow("copy-input");
  const inspectRow = commandRow("inspect");
  await copyRow.scrollIntoViewIfNeeded();
  await expect(copyRow).toBeInViewport();
  await expect(copyRow.getByText("copy", { exact: true })).toBeVisible();
  await expect(copyRow.getByText("文本", { exact: true })).toHaveCount(1);
  await expect(inspectRow.getByText("文本", { exact: true })).toHaveCount(1);
  await expect(inspectRow.getByText("图片", { exact: true })).toBeVisible();
  await expect(inspectRow.getByText("文件与目录", { exact: true })).toBeVisible();
  await page.screenshot({ path: test.info().outputPath("market-detail.png") });
  await page.getByRole("button", { name: "打开", exact: true }).click();
  await expect
    .poll(async () =>
      ((await invoke(page, "usage_list", { limit: 80 })) as Array<{ target: string }>).some(
        (entry) => entry.target === pluginId + ":inspect",
      ),
    )
    .toBe(true);
  await expect
    .poll(
      () =>
        native.browser
          .contexts()[0]!
          .pages()
          .filter((view) => view.url().includes(pluginId + "/dist/index.html")).length,
    )
    .toBe(1);
});

async function packageBuild(directory: string, manifest: Record<string, unknown>): Promise<string> {
  await mkdir(directory, { recursive: true });
  for (const name of ["dist", "assets"])
    await cp(join(fixture, name), join(directory, name), { recursive: true });
  await writeFile(join(directory, "sol.plugin.json"), JSON.stringify(manifest));
  return directory;
}
function compatManifest(id: string, version: string, engines: string): Record<string, unknown> {
  return pluginManifest({
    id,
    version,
    engines: { sol: engines },
    name: "兼容性验收插件",
    description: "SDK 兼容性验收",
    icon: "assets/icon.svg",
    commands: [
      {
        code: "inspect",
        name: "查看输入",
        type: "ui",
        entry: "dist/index.html",
        presentation: "embedded",
        detachable: true,
        matches: [{ type: "keyword", value: "inspect" }],
      },
    ],
  });
}

test("安装预览拒绝与当前 Sol SDK 不兼容的插件包", async ({ page, native }) => {
  const directory = await packageBuild(
    join(native.root, "incompatible-sdk"),
    compatManifest("com.sol.incompatible-build", "0.1.0", ">=99.0.0"),
  );
  await expect(invoke(page, "plugins_prepare", { path: directory })).rejects.toMatchObject({
    code: "INCOMPATIBLE_SDK",
  });
});

test("不兼容插件可见但禁用，启用返回 INCOMPATIBLE_SDK，搜索不可见且可卸载", async ({
  page,
  native,
}) => {
  const id = "com.sol.sdk-gated";
  const directory = await packageBuild(
    join(native.root, "sdk-gated"),
    compatManifest(id, "0.1.0", "^0.1.0"),
  );
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: directory });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  await native.terminate();
  const installed = join(native.root, "plugins", id, "0.1.0", "sol.plugin.json");
  const manifest = JSON.parse(await readFile(installed, "utf8"));
  manifest.engines = { sol: ">=99.0.0" };
  await writeFile(installed, JSON.stringify(manifest));
  const host = await native.restart();
  const row = (await invoke<PluginSummary[]>(host, "plugins_list")).find(
    (plugin) => plugin.id === id,
  )!;
  expect(row).toMatchObject({
    enabled: false,
    commands: [],
    incompatible: { required: ">=99.0.0", current: "0.1.0" },
  });
  await expect(
    invoke(host, "plugins_enable", { pluginId: id, enabled: true }),
  ).rejects.toMatchObject({ code: "INCOMPATIBLE_SDK" });
  expect(
    (await invoke<PluginSummary[]>(host, "plugins_list")).find((plugin) => plugin.id === id)
      ?.enabled,
  ).toBe(false);
  expect(
    (await invoke<{ pluginId: string }[]>(host, "plugins_commands")).some(
      (command) => command.pluginId === id,
    ),
  ).toBe(false);
  // 不兼容插件不进入搜索：输入其指令关键词不应出现任何结果。
  const search = host.getByRole("combobox", { name: "搜索应用", exact: true });
  await search.fill("inspect");
  await expect(host.getByRole("option", { name: /查看输入/ })).toHaveCount(0);
  await search.fill("");
  await invoke(host, "commands_run", { commandId: "sol:plugins" });
  const list = host.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "兼容性验收插件", exact: true }).click();
  await expect(host.getByText("不兼容", { exact: true })).toBeVisible();
  await expect(host.getByRole("tab", { name: "设置", exact: true })).toHaveCount(0);
  await host.getByRole("button", { name: "卸载", exact: true }).first().click();
  await host.getByRole("button", { name: "卸载", exact: true }).last().click();
  await expect
    .poll(async () =>
      (await invoke<PluginSummary[]>(host, "plugins_list")).some((plugin) => plugin.id === id),
    )
    .toBe(false);
  expect(await readdir(join(native.root, "plugins"))).not.toContain(id);
});

test("旧清单记录显示加载失败并可无清单卸载", async ({ page, native }) => {
  const id = "com.sol.legacy-record";
  const directory = await packageBuild(
    join(native.root, "legacy-record"),
    compatManifest(id, "0.1.0", "^0.1.0"),
  );
  const draft = await invoke<PluginInstallDraft>(page, "plugins_prepare", { path: directory });
  await invoke(page, "plugins_install", { token: draft.token, permissions: [] });
  await native.terminate();
  const installed = join(native.root, "plugins", id, "0.1.0", "sol.plugin.json");
  const manifest = JSON.parse(await readFile(installed, "utf8"));
  manifest.schemaVersion = 1;
  await writeFile(installed, JSON.stringify(manifest));
  const host = await native.restart();
  const row = (await invoke<PluginSummary[]>(host, "plugins_list")).find(
    (plugin) => plugin.id === id,
  )!;
  expect(row).toMatchObject({
    name: "兼容性验收插件",
    version: "0.1.0",
    enabled: false,
    broken: { code: "INVALID_ARGUMENT", installedVersion: "0.1.0" },
  });
  await invoke(host, "commands_run", { commandId: "sol:plugins" });
  const list = host.getByRole("complementary", { name: "插件列表", exact: true });
  await list.getByRole("button", { name: "兼容性验收插件", exact: true }).click();
  await expect(host.getByText("加载失败", { exact: true })).toBeVisible();
  await host.getByRole("button", { name: "卸载", exact: true }).first().click();
  await host.getByRole("button", { name: "卸载", exact: true }).last().click();
  await expect
    .poll(async () =>
      (await invoke<PluginSummary[]>(host, "plugins_list")).some((plugin) => plugin.id === id),
    )
    .toBe(false);
  expect(await readdir(join(native.root, "plugins"))).not.toContain(id);
  expect(
    await readFile(join(native.root, "plugin-settings", `${id}.json`), "utf8").catch(() => null),
  ).toBeNull();
});
