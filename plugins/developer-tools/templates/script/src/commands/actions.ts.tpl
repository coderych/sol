import { sol } from "@sol/sdk";

sol.commands.register("copyInput", async (ctx) => {
  const settings = await sol.settings.get();
  const prefix = typeof settings.values.prefix === "string" ? settings.values.prefix : "";
  const input = ctx.input?.kind === "text" ? ctx.input.text : ctx.query;
  await sol.clipboard.writeText(`${prefix}${input}`, {
    invocationId: ctx.invocationId,
    signal: ctx.signal,
  });
});

void sol.commands.ready();
