import { sol, SolError } from "@sol/sdk";
import { ENGINES, searchUrl, stripAlias, type SearchEngine } from "../engines.js";

function register(engine: SearchEngine, handler: string): void {
  sol.commands.register(handler, async (context) => {
    const raw = context.input?.kind === "text" ? context.input.text : context.query;
    const query = stripAlias(raw, ENGINES[engine].aliases);
    if (query.length === 0) {
      throw new SolError("INVALID_ARGUMENT", "请输入要搜索的内容");
    }
    await sol.system.openUrl(searchUrl(engine, query), {
      invocationId: context.invocationId,
      signal: context.signal,
    });
  });
}

register("google", "searchGoogle");
register("bing", "searchBing");
register("baidu", "searchBaidu");
register("duckduckgo", "searchDuckDuckGo");
void sol.commands.ready();
