<script setup lang="ts">
import { ref } from "vue";
import { sol } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { supported, busy, sharedState, runStep, invocationOptions } = useLabRuntime();

const httpUrl = ref("https://httpbin.org/get");
const secretValue = ref("demo-secret-token");
const kvKey = ref("sdk-demo:counter");
const kvValue = ref("42");
const processFilter = ref("");

const checkHttpAuth = () =>
  runStep("http.getAuthStatus", "查看 HTTP 授权状态", () => sol.http.getAuthStatus());

const requestHttpAuth = () =>
  runStep("http.authorize", "请求域名授权", () => sol.http.authorize(invocationOptions()));

const sendHttpGet = () =>
  runStep("http.request", "发送 HTTP GET 请求", () =>
    sol.http.request(
      { url: httpUrl.value, method: "GET", responseType: "json" },
      invocationOptions(),
    ),
  );

const sendHttpStream = () =>
  runStep("http.stream", "发送 SSE 流式请求", async () => {
    const chunks: string[] = [];
    const res = await sol.http.stream(
      { url: httpUrl.value, method: "GET", stream: true },
      { onEvent: (ev) => chunks.push(ev), ...invocationOptions() },
    );
    return { status: res.status, chunkCount: chunks.length };
  });

const readSettings = () => runStep("settings.get", "读取插件设置", () => sol.settings.get());

const updateSettings = () =>
  runStep("settings.set", "更新插件设置", async () => {
    const current = await sol.settings.get();
    return sol.settings.set(
      { ...current.values, retryCount: 5 },
      { expectedRevision: current.revision },
    );
  });

const resetSettings = () =>
  runStep("settings.reset", "重置为默认设置", async () => {
    const current = await sol.settings.get();
    return sol.settings.reset({ expectedRevision: current.revision });
  });

const hasSecret = () =>
  runStep("settings.hasSecret", "检查凭据是否存在", () => sol.settings.hasSecret("demoSecret"));

const setSecret = () =>
  runStep("settings.setSecret", "写入系统凭据", () =>
    sol.settings.setSecret("demoSecret", secretValue.value),
  );

const getSecretSummary = () =>
  runStep("settings.getSecret", "读取系统凭据摘要（不回显明文）", async () => {
    const secret = await sol.settings.getSecret("demoSecret");
    return { exists: Boolean(secret), length: secret?.length ?? 0 };
  });

const removeSecret = () =>
  runStep("settings.removeSecret", "删除系统凭据", () => sol.settings.removeSecret("demoSecret"));

const kvSet = () =>
  runStep("storage.set", "写入 KV 存储", () => sol.storage.set(kvKey.value, kvValue.value));

const kvGet = () => runStep("storage.get", "读取 KV 存储", () => sol.storage.get(kvKey.value));

const kvKeys = () => runStep("storage.keys", "列出 KV 键", () => sol.storage.keys(""));

const kvRemove = () =>
  runStep("storage.remove", "删除 KV 存储", () => sol.storage.remove(kvKey.value));

const listInterfaces = () =>
  runStep("network.interfaces", "列出网卡接口", () => sol.network.interfaces());

const getLocalIp = () =>
  runStep("network.getLocalIp", "获取首选本机 IP", () =>
    sol.network.getLocalIp({ family: "ipv4" }),
  );

const listProcesses = () =>
  runStep("process.list", "查询系统进程", async () => {
    const list = await sol.process.list(
      processFilter.value ? { name: processFilter.value } : undefined,
    );
    sharedState.processes = list.slice(0, 10);
    return sharedState.processes;
  });

const terminateProcess = (pid: number, startedAt: string) =>
  runStep("process.terminate", `终止进程 ${pid}`, async () => {
    const ok = await sol.ui.confirm({
      title: "终止进程确认",
      message: `确认向进程 PID ${pid} 发送优雅终止信号？`,
    });
    if (!ok) return "已取消";
    return sol.process.terminate({ pid, startedAt }, "graceful", invocationOptions());
  });

const runSystemAction = (action: "lock" | "sleep" | "empty-recycle-bin") =>
  runStep("system.run", `执行系统动作: ${action}`, async () => {
    const ok = await sol.ui.confirm({
      title: "系统动作确认",
      message: `即将执行系统动作「${action}」，是否继续？`,
      confirmLabel: "确认执行",
      cancelLabel: "取消",
    });
    if (!ok) return "已取消";
    return sol.system.run(action, invocationOptions());
  });

const testLogs = () =>
  runStep("log.info", "写入四级宿主日志", () => {
    sol.log.debug("SDK Demo debug log");
    sol.log.info("SDK Demo info log");
    sol.log.warn("SDK Demo warn log");
    sol.log.error("SDK Demo error log");
    return { logged: ["debug", "info", "warn", "error"] };
  });

const getDownloadsPath = () =>
  runStep("system.getPath", "获取下载目录", () => sol.system.getPath("downloads"));
const playBeep = () =>
  runStep("system.beep", "系统提示音", () => sol.system.beep(invocationOptions()));
const getActiveWindowInfo = () =>
  runStep("system.getActiveWindow", "当前前台窗口", () =>
    sol.system.getActiveWindow(invocationOptions()),
  );
const getFolderPath = () =>
  runStep("system.getCurrentFolderPath", "资源管理器路径", () =>
    sol.system.getCurrentFolderPath(invocationOptions()),
  );
const getBrowserUrl = () =>
  runStep("system.getCurrentBrowserUrl", "浏览器当前标签", () =>
    sol.system.getCurrentBrowserUrl(invocationOptions()),
  );
const openDemoUrl = () =>
  runStep("system.openUrl", "打开官网链接", () =>
    sol.system.openUrl("https://github.com", invocationOptions()),
  );
const showDemoNotification = () =>
  runStep("notification.show", "发送系统通知", () =>
    sol.notification.show(
      { title: "Sol SDK Demo", body: "来自 net-sys-lab 的系统通知" },
      invocationOptions() ?? {},
    ),
  );
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="grid grid-cols-1 gap-4 @lg/demo:grid-cols-2">
      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">1. HTTP 与 SSE 流式客户端 (http.*)</h2>
        <Input v-model="httpUrl" class="mb-2 h-8 text-xs" placeholder="请求 URL" />
        <div class="flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" :disabled="!!busy" @click="checkHttpAuth">
            授权状态
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="requestHttpAuth">
            请求授权
          </Button>
          <Button size="sm" :disabled="!!busy" @click="sendHttpGet">HTTP GET</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="sendHttpStream">
            SSE Stream
          </Button>
        </div>
      </div>

      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">2. 设置、凭据与 KV 存储 (settings / storage)</h2>
        <div class="mb-2 flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" :disabled="!!busy" @click="readSettings"
            >读设置</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="updateSettings"
            >写设置</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="resetSettings"
            >重置</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="hasSecret">查密钥</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="setSecret">写密钥</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="getSecretSummary">
            读密钥摘要
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="removeSecret"
            >删密钥</Button
          >
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          <Input v-model="kvKey" class="h-8 w-36 text-xs" placeholder="KV key" />
          <Input v-model="kvValue" class="h-8 w-24 text-xs" placeholder="KV value" />
          <Button size="sm" variant="outline" :disabled="!!busy" @click="kvSet">set</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="kvGet">get</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="kvKeys">keys</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="kvRemove">remove</Button>
        </div>
      </div>
    </div>

    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">
        3. 网络、系统上下文、通知与日志 (network / system / log)
      </h2>
      <div class="flex flex-wrap gap-1.5">
        <Button size="sm" variant="outline" :disabled="!!busy" @click="listInterfaces"
          >网卡列表</Button
        >
        <Button size="sm" variant="outline" :disabled="!!busy" @click="getLocalIp">首选 IP</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="getDownloadsPath">
          下载目录
        </Button>
        <template v-if="supported.has('system:window')">
          <Button size="sm" variant="outline" :disabled="!!busy" @click="playBeep"> Beep </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="getActiveWindowInfo">
            前台窗口
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="getFolderPath">
            资源管理器路径
          </Button>
        </template>
        <Button
          v-if="supported.has('system:browser-url')"
          size="sm"
          variant="outline"
          :disabled="!!busy"
          @click="getBrowserUrl"
        >
          浏览器 URL
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="openDemoUrl">
          openUrl
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="runSystemAction('lock')">
          锁屏(需确认)
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="showDemoNotification">
          系统通知
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="testLogs">写四级日志</Button>
      </div>
    </div>

    <div class="rounded-lg border border-border bg-card p-3">
      <div class="mb-2 flex items-center justify-between gap-2">
        <h2 class="text-sm font-semibold">4. 进程查询与终止 (process.list / terminate)</h2>
        <div class="flex items-center gap-2">
          <Input v-model="processFilter" class="h-8 w-40 text-xs" placeholder="进程名过滤" />
          <Button size="sm" :disabled="!!busy" @click="listProcesses">查询进程</Button>
        </div>
      </div>
      <div v-if="sharedState.processes.length" class="max-h-32 space-y-1 overflow-auto text-xs">
        <div
          v-for="proc in sharedState.processes"
          :key="`${proc.pid}-${proc.startedAt}`"
          class="flex items-center justify-between rounded border border-border px-2 py-1"
        >
          <span class="truncate font-mono">{{ proc.pid }} · {{ proc.name }}</span>
          <Button
            size="sm"
            variant="ghost"
            :disabled="!!busy || !proc.terminationAllowed"
            @click="terminateProcess(proc.pid, proc.startedAt)"
          >
            终止
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
