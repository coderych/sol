import { sol, type InvocationContext } from "@sol/sdk";

function text(context: InvocationContext): string {
  const args = context.args;
  if (args && typeof args === "object" && !Array.isArray(args) && typeof args.text === "string") {
    return args.text;
  }
  return context.input?.kind === "text" ? context.input.text : context.query || "你好，Sol Demo";
}

async function echo(
  context: InvocationContext,
): Promise<{ data: { text: string; length: number } }> {
  const value = text(context);
  const length = Array.from(value).length;
  const settings = await sol.settings.get<{ greeting?: string }>();
  const greeting = typeof settings.values.greeting === "string" ? settings.values.greeting : "你好";
  await sol.storage.set("last-action", { text: value, length });
  await sol.ui.toast({ message: `${greeting}：${value}`, tone: "success" });
  return { data: { text: value, length } };
}

sol.commands.register("echo", echo);

sol.commands.register("summary", async (context) => {
  const value = text(context);
  const length = Array.from(value).length;
  await sol.ui.toast({ message: `文本共 ${length} 个字符`, tone: "success" });
  return { data: { text: value, length } };
});

sol.commands.register("keep", async (context) => {
  const value = text(context);
  const length = Array.from(value).length;
  await sol.ui.toast({ message: `保留搜索：${value}`, tone: "success" });
  return { data: { text: value, length } };
});

sol.commands.register("copy", async (context) => {
  const value = text(context);
  await sol.clipboard.writeText(value, {
    invocationId: context.invocationId,
    signal: context.signal,
  });
  return { data: { text: value } };
});

sol.commands.register("fail", () => {
  throw new Error("Demo 主动触发错误：宿主应提示失败并继续响应。");
});

void sol.commands.ready().catch((error: unknown) => {
  sol.log.error("script demo 握手失败", {
    message: error instanceof Error ? error.message : String(error),
  });
});
