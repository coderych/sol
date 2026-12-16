import { sol, SolError } from "@sol/sdk";
import { normalizeOptions, parseQueryOptions, pickAddress } from "../address.js";

sol.commands.register("copyIp", async (context) => {
  const call = { invocationId: context.invocationId, signal: context.signal };
  const snapshot = await sol.settings.get(call);
  const options = parseQueryOptions(context.query, normalizeOptions(snapshot.values));
  const interfaces = await sol.network.interfaces(call);
  const picked = pickAddress(interfaces, options);
  if (!picked) {
    throw new SolError("NOT_FOUND", "没有找到符合条件的本机 IP 地址");
  }
  await sol.clipboard.writeText(picked.address, call);
  await sol.ui
    .toast({
      message: `已复制本机 IP：${picked.address}（${picked.interfaceName}）`,
      tone: "success",
    })
    .catch(() => {});
});

void sol.commands.ready();
