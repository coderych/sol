import { sol, SolError, type JsonValue } from "@sol/sdk";
import { findSite, normalizeSiteUrl, readSites } from "../lib/sites.js";

sol.commands.register("openSite", async (context) => {
  const call = { invocationId: context.invocationId, signal: context.signal };
  const snapshot = await sol.settings.get<{ sites: JsonValue }>(call);
  const sites = readSites(snapshot.values.sites);
  const site = findSite(sites, context.variantId);
  if (!site) {
    throw new SolError(
      "NOT_FOUND",
      "网站已删除或不在此插件中，请在「网页快开」设置里检查保存的网站",
    );
  }
  const url = normalizeSiteUrl(site.url);
  if (!url) {
    throw new SolError(
      "INVALID_ARGUMENT",
      `「${site.name}」的网址无效，请在设置中填写 http:// 或 https:// 开头的地址`,
    );
  }
  await sol.system.openUrl(url, call);
});

void sol.commands.ready();
