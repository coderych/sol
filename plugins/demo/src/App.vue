<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { sol, SDK_VERSION, API_VERSION, type InvocationContext } from "@sol/sdk";
import { Button, Input, ScrollArea } from "@sol/ui";

const current = ref<InvocationContext | null>(null);
const draft = ref("");
const subInput = ref("尚未输入");
const events = ref<string[]>([]);
const result = ref("请选择一个测试按钮。结果来自真实宿主接口。");
const revision = ref(0);
const accent = ref("blue");
const counter = ref(0);
const busy = ref(true);
const title = ref("页面测试台");
const presentation = ref("embedded");
function record(message: string) {
  events.value = [message, ...events.value].slice(0, 8);
}
async function run(label: string, task: () => Promise<unknown>) {
  busy.value = true;
  try {
    const value = await task();
    result.value = `${label}：成功\n${JSON.stringify(value ?? null, null, 2)}`;
  } catch (error) {
    result.value = `${label}：失败\n${error instanceof Error ? error.message : String(error)}`;
  } finally {
    busy.value = false;
  }
}
const off = [
  sol.lifecycle.onEnter(async (context) => {
    busy.value = true;
    try {
      current.value = context;
      presentation.value = (await sol.host.getInfo()).presentation;
      title.value =
        {
          guide: "插件能力测试指南",
          text: "文本输入",
          ip: "IP 地址匹配",
          url: "网页链接匹配",
          order: "订单编号匹配",
          file: "文件匹配",
          folder: "文件夹匹配",
          image: "图片匹配",
          window: "直接打开独立窗口",
          multi: "多实例窗口对照",
        }[context.commandCode] ?? "页面测试台";
      record(`进入页面：${context.trigger === "plugin" ? "插件调用" : "启动器调用"}`);
      const settings = await sol.settings.get();
      revision.value = settings.revision;
      accent.value = String(settings.values.accent ?? "blue");
      const saved = await sol.storage.get("page-count");
      counter.value = typeof saved === "number" ? saved : 0;
      await sol.ui.setSubInput({ value: "", placeholder: "输入文字并按 Enter 验证子输入…" });
    } catch (error) {
      result.value = `初始化失败：${error instanceof Error ? error.message : String(error)}`;
    } finally {
      busy.value = false;
    }
  }),
  sol.ui.onSubInput((event) => {
    subInput.value = event.value || "（空）";
    record(`子输入${event.event === "submit" ? "提交" : "变化"}：${subInput.value}`);
  }),
  sol.lifecycle.onPresentationChange((mode) => {
    presentation.value = mode;
    record(
      `窗口模式变化：${mode === "detached" ? "独立窗口" : mode === "overlay" ? "覆盖层" : "主窗口面板"}`,
    );
  }),
  sol.lifecycle.onLeave((reason) => record(`离开页面：${reason}`)),
  sol.settings.onChange((snapshot) => {
    revision.value = snapshot.revision;
    accent.value = String(snapshot.values.accent ?? "blue");
    record("已收到配置变化事件");
  }),
];
async function saveCounter() {
  await run("持久计数", async () => {
    const saved = await sol.storage.get("page-count");
    const next = (typeof saved === "number" ? saved : 0) + 1;
    counter.value = next;
    await sol.storage.set("page-count", next);
    return { count: next };
  });
}
async function changeAccent() {
  await run("修改配置", async () => {
    const next = await sol.settings.get();
    const updated = await sol.settings.set(
      { ...next.values, accent: accent.value === "blue" ? "green" : "blue" },
      { expectedRevision: next.revision },
    );
    accent.value = String(updated.values.accent);
    revision.value = updated.revision;
    return updated;
  });
}
const detach = () => run("分离窗口", () => sol.window.detach());
const writeClipboard = () =>
  run("写入剪贴板", () =>
    sol.clipboard.writeText(draft.value, { invocationId: current.value?.invocationId }),
  );
const readClipboard = () =>
  run("读取剪贴板", () => sol.clipboard.read({ invocationId: current.value?.invocationId }));
const notify = () =>
  run("发送通知", () => sol.ui.toast({ message: "页面测试台：系统通知测试成功", tone: "success" }));
const confirm = () =>
  run("确认框", () =>
    sol.ui.confirm({
      title: "确认框测试",
      message: "这是交互测试，不执行其他操作。请选择确认或取消。",
    }),
  );
const callEcho = () =>
  run("调用 script 回显指令", () =>
    sol.commands.call(
      "dev.sol.demo-script:echo",
      { args: { text: draft.value || "你好，Sol Demo" } },
      { invocationId: current.value?.invocationId },
    ),
  );
const hostInfo = () => run("宿主版本", () => sol.host.getInfo());
const capabilities = () =>
  run("能力探测", () => sol.host.getCapabilities(["clipboard:read", "screen:capture"]));
const denied = () =>
  run("未授权密钥读取（预期拒绝）", () =>
    sol.settings.getSecret("apiKey", { invocationId: current.value?.invocationId }),
  );
onMounted(async () => {
  await sol.commands.ready();
  record("宿主握手完成");
});
onBeforeUnmount(() => off.forEach((unsubscribe) => unsubscribe()));
</script>

<template>
  <ScrollArea class="h-full w-full min-w-0"
    ><main
      class="min-w-0 w-full space-y-5 overflow-x-hidden p-5 text-sm"
      :class="{ green: accent === 'green' }"
    >
      <p class="eyebrow">SOL DEMO / ui 插件，逐项验证</p>
      <h1>{{ title }}</h1>
      <p class="hint">每个区域对应一种宿主能力。先操作，再对照“预期”与下方真实结果。</p>
      <section class="block case">
        <h2>输入与匹配</h2>
        <p>
          返回搜索后输入 192.168.1.1、https://example.com 或 SOL-2026，对应
          IP、链接、订单指令应出现。普通文本应出现“检查文本输入”。
        </p>
        <p>
          从资源管理器复制文件或文件夹后粘贴到搜索框，或直接拖入，应出现对应检查指令。文件夹名称带点、文件无扩展名也应正确识别。复制单张图片文件或截图后粘贴，应出现“检查图片输入”；多张图片或混合文件仍作为文件组。
        </p>
        <p>
          预期：底部“当前调用与输入”显示真实 query / input；图片显示资源
          ID、类型与尺寸。空输入打开指南时 input 为 null 是正常结果。
        </p>
      </section>
      <section class="block case">
        <h2>窗口、焦点与状态保留</h2>
        <ol>
          <li>在下面输入一段草稿。</li>
          <li>通过更多菜单分离窗口，再收回主窗口。草稿应保留，生命周期记录应新增模式变化。</li>
          <li>打开更多菜单时，页面内容应持续可见。</li>
          <li>在页面或 header 内按 Esc，应回到搜索并聚焦输入框。</li>
        </ol>
        <Input
          v-model="draft"
          aria-label="验证状态保留的草稿"
          placeholder="在这里输入草稿，再分离 / 收回窗口验证是否保留…"
        />
        <p>
          header 子输入：<strong>{{ subInput }}</strong>
        </p>
        <div class="row">
          <Button v-if="presentation === 'embedded'" @click="detach">分离窗口</Button>
          ><Button @click="current && sol.commands.complete(current.invocationId)">
            完成并返回搜索
          </Button>
        </div>
      </section>
      <div class="grid">
        <section class="block">
          <h2>配置读写与变化事件</h2>
          <p>当前配置版本：{{ revision }}；强调色：{{ accent === "blue" ? "蓝色" : "绿色" }}。</p>
          <p class="hint">预期：切换后版本增加；重新打开仍保持；设置页与其他实例能收到变化。</p>
          <Button :disabled="busy" @click="changeAccent">切换强调色</Button>
        </section>
        <section class="block">
          <h2>持久存储与实例隔离</h2>
          <p>插件内共享计数：{{ counter }}</p>
          <p class="hint">预期：点击递增；关闭后重开仍保留。多个窗口共享存储，但各自草稿独立。</p>
          <Button :disabled="busy" @click="saveCounter">计数 +1 并保存</Button>
        </section>
        <section class="block">
          <h2>剪贴板写入与读取</h2>
          <p class="hint">点击写入会替换系统剪贴板。用草稿作为测试文本，随后读取应一致。</p>
          <div class="row">
            <Button :disabled="busy || !draft" @click="writeClipboard">写入草稿</Button
            ><Button :disabled="busy" @click="readClipboard">读取剪贴板</Button>
          </div>
        </section>
        <section class="block">
          <h2>系统通知与确认框</h2>
          <p class="hint">预期：通知显示在系统通知区；确认 / 取消分别返回 true / false。</p>
          <div class="row">
            <Button :disabled="busy" @click="notify">发送系统通知</Button
            ><Button :disabled="busy" @click="confirm">打开确认框</Button>
          </div>
        </section>
      </div>
      <section class="block">
        <h2>无界面动作与指令调用</h2>
        <p>
          返回搜索执行“回显输入”或“统计字数”：系统通知显示实际结果，成功后窗口默认隐藏。“保留搜索”指令应保留窗口；“触发可恢复错误”应提示错误且宿主仍可用。
        </p>
        <p>下方调用同一个 Demo 的动作，返回值应与草稿一致；子调用不会隐藏当前页面。</p>
        <Button :disabled="busy" @click="callEcho">调用回显动作</Button>
      </section>
      <section class="block">
        <h2>权限边界与版本兼容</h2>
        <p>
          SDK {{ SDK_VERSION }} / API {{ API_VERSION }}。宿主按 API 协议判断兼容；同协议内允许 SDK
          版本不同。未声明 secrets:read，读取密钥应被拒绝。
        </p>
        <div class="row">
          <Button :disabled="busy" @click="hostInfo">读取宿主版本</Button>
          <Button :disabled="busy" @click="capabilities">探测能力</Button>
          <Button :disabled="busy" @click="denied">验证权限拒绝</Button>
        </div>
      </section>
      <section class="block status">
        <h2>最近一次接口结果</h2>
        <pre>{{ result }}</pre>
      </section>
      <section class="block">
        <h2>生命周期记录（最新在前）</h2>
        <ul>
          <li v-for="(event, index) in events" :key="index">{{ event }}</li>
        </ul>
      </section>
      <section class="block">
        <h2>当前调用与输入</h2>
        <pre>{{
          JSON.stringify(
            { command: current?.commandCode, query: current?.query, input: current?.input ?? null },
            null,
            2,
          )
        }}</pre>
      </section>
      <section class="block">
        <h2>单实例与多实例如何验证</h2>
        <p>
          返回搜索，连续运行“Demo
          测试指南”：复用同一会话，已有草稿保留。连续运行“打开多实例窗口”：应出现多个独立窗口，各自草稿不同；“直接打开独立窗口”则直接进入独立窗口。
        </p>
      </section>
    </main></ScrollArea
  >
</template>
<style scoped>
h1 {
  font-size: 24px;
  font-weight: 650;
}
h2 {
  font-size: 16px;
  font-weight: 600;
}
.block {
  display: grid;
  min-width: 0;
  gap: 12px;
  padding: 20px;
  border: 1px solid var(--border);
  border-radius: var(--radius-lg);
}
.case {
  border-left: 3px solid var(--primary);
}
.hint,
.eyebrow {
  color: var(--muted-foreground);
}
.eyebrow {
  font-size: 12px;
  letter-spacing: 0.08em;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.grid {
  display: grid;
  gap: 16px;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
}
pre {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  font-size: 12px;
}
ol {
  list-style: decimal;
  padding-left: 20px;
}

.green {
  --test-accent: #19724b;
}
.green .eyebrow {
  color: var(--test-accent);
}
.green .case {
  border-left-color: var(--test-accent);
}
</style>
