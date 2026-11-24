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
  try {
    await sol.notification.show(
      { title: "已复制本机 IP", body: `${picked.address}（${picked.interfaceName}）` },
      call,
    );
  } catch {
    // 复制已完成；通知失败不回滚结果，也不让启动器停留。
  }
});

void sol.commands.ready();
