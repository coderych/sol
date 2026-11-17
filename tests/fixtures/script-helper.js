// 仅用于原生 E2E：在真实 helper 中制造无法通过普通 SDK handler 触发的协议和进程故障。
(function () {
  const bridge = globalThis.__SOL_TRANSPORT__;
  bridge.subscribe(({ type, payload }) => {
    if (type !== "invoke") return;
    const { query, invocationId } = payload.context;
    if (query === "crash") throw new Error("模拟 helper 异常退出");
    if (query === "hang") {
      for (;;) {
        // 同步计算不会让出控制权，宿主必须能从进程外终止它。
      }
    }
    const count = (globalThis.calls = (globalThis.calls ?? 0) + 1);
    setTimeout(() => {
      const response = bridge.invoke({
        requestId: "settings",
        invocationId,
        method: "settings.get",
        params: {},
      });
      bridge.send({
        type: "complete",
        invocationId: query === "stale" ? "expired" : invocationId,
        result: { data: { count, prefix: response.result.values.prefix } },
      });
    }, 5);
  });
  bridge.invoke({
    requestId: "ready",
    method: "commands.ready",
    params: { apiVersion: 1, handlers: ["copyInput"] },
  });
})();
