import { sol } from "@sol/sdk";
sol.commands.register("echo", async (context) => {
  const settings = await sol.settings.get();
  const message =
    context.args && typeof context.args === "object" && !Array.isArray(context.args)
      ? context.args.message
      : null;
  sol.log.info("SDK script invoked", { commandCode: context.commandCode });
  return {
    data: {
      message: typeof message === "string" ? message : settings.values.message,
      query: context.query,
      trigger: context.trigger,
    },
  };
});
void sol.commands.ready();
