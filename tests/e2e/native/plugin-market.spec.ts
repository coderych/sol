import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { Page } from "@playwright/test";
import type {
  PluginInstallDraft,
  PluginMarketSnapshot,
  PluginMarketSource,
  PluginSummary,
} from "@sol/core";
import { test, expect, invoke, nativeSettings } from "../support/native-host";

const execute = promisify(execFile);
const fixture = fileURLToPath(new URL("../../../plugins/test-toolbox/", import.meta.url));
const packScript = fileURLToPath(new URL("../../fixtures/market-package.ps1", import.meta.url));
const pluginId = "com.sol.test-toolbox";
type IndexEntry = { id: string; version: string; url: string; sha256: string; name?: string };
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
    url,
    sha256: createHash("sha256")
      .update(await readFile(archive))
      .digest("hex"),
    name,
  };
}
async function index(root: string, plugins: IndexEntry[]): Promise<void> {
  await mkdir(root, { recursive: true });
  await writeFile(join(root, "index.json"), JSON.stringify({ schemaVersion: 1, plugins }));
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
  const requests: string[] = [];
  const server = createServer(async (request, response) => {
    requests.push(request.url!);
    if (request.url === "/market/index.json")
      response.end(
        JSON.stringify({ schemaVersion: 1, plugins: [{ ...second, url: "redirect.zip" }] }),
      );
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
  await page
    .getByRole("complementary", { name: "插件列表", exact: true })
    .getByRole("button", { name: "市场验收插件", exact: true })
    .click();
  await expect(page.getByRole("combobox", { name: "版本与来源", exact: true })).toContainText(
    "2.0.0 · original",
  );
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
  await native.terminate();
  await writeFile(
    join(native.root, "plugins", pluginId, "2.0.0", "sol.plugin.json"),
    "invalid-manifest",
  );
  const damaged = await native.restart();
  expect(
    (await invoke<PluginSummary[]>(damaged, "plugins_list")).some(
      (plugin) => plugin.id === pluginId,
    ),
  ).toBe(false);
  snapshot = await market(damaged);
  await expect(
    prepare(
      damaged,
      snapshot.plugins[0]!.offers.find((offer) => offer.sourceId === "other")!.offerId,
    ),
  ).rejects.toMatchObject({ code: "CONFLICT" });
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

test("市场页面即时保存来源、搜索和安装预览，插件页面不能访问管理命令", async ({ page, native }) => {
  const root = join(native.root, "market");
  const entry = await packageEntry(root, "1.0.0");
  await index(root, [entry]);
  await invoke(page, "commands_run", { commandId: "sol:plugins" });
  await page.getByRole("button", { name: "管理插件源", exact: true }).click();
  await page.getByRole("button", { name: "添加来源", exact: true }).click();
  await page.getByRole("textbox", { name: "来源地址", exact: true }).fill(join(root, "index.json"));
  await page.getByRole("textbox", { name: "来源地址", exact: true }).press("Tab");
  await expect.poll(async () => (await nativeSettings(page)).value.pluginSources.length).toBe(1);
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
  await page.getByRole("button", { name: "检查安装", exact: true }).click();
  await expect(page.getByText("SHA-256: " + entry.sha256, { exact: true })).toBeVisible();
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
  await page.getByRole("tab", { name: "版本与来源", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "版本与来源", exact: true })).toContainText(
    "1.0.0",
  );
  await page.getByRole("button", { name: "检查安装", exact: true }).click();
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
  await page.getByText("复制输入", { exact: true }).scrollIntoViewIfNeeded();
  await expect(page.getByText("复制输入", { exact: true })).toBeInViewport();
  await expect(page.getByText("文本", { exact: true })).toHaveCount(2);
  await expect(page.getByText("图片", { exact: true })).toBeVisible();
  await expect(page.getByText("文件与目录", { exact: true })).toBeVisible();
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
