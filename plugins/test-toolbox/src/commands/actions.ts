import { sol } from "@sol/sdk";
sol.commands.register("copyInput", async (ctx) => {
  const settings = await sol.settings.get<{ prefix: string }>();
  const text = ctx.input?.kind === "text" ? ctx.input.text : ctx.query;
  await sol.clipboard.writeText(settings.values.prefix + text, {
    invocationId: ctx.invocationId,
    signal: ctx.signal,
  });
});
void sol.commands.ready();
