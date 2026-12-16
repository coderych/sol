import { sol, SolError, type JsonValue } from "@sol/sdk";
import { evaluate, formatNumber, stripCalcTrigger } from "../lib/expression.js";

sol.commands.register("calculate", async (context) => {
  const capsule = context.input?.kind === "text" ? context.input.text : "";
  const expression = stripCalcTrigger(capsule?.trim() ? capsule : context.query);
  if (!expression) {
    throw new SolError("INVALID_ARGUMENT", "请输入算式，例如 = 1+2*3");
  }
  const result = evaluate(expression);
  if (!result.ok) throw new SolError("INVALID_ARGUMENT", `无法计算：${result.error}`);
  const snapshot = await sol.settings.get<Record<string, JsonValue>>({
    invocationId: context.invocationId,
    signal: context.signal,
  });
  const precision = typeof snapshot.values.precision === "number" ? snapshot.values.precision : 4;
  const thousands = snapshot.values.thousands !== false;
  const text = formatNumber(result.value, precision, thousands);
  await sol.clipboard.writeText(text, {
    invocationId: context.invocationId,
    signal: context.signal,
  });
  await sol.ui.toast({ message: `${expression} = ${text}`, tone: "success" });
});

void sol.commands.ready();
