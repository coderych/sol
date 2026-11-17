<script setup lang="ts">
import { computed, ref } from "vue";
import { Button, Input, ScrollArea } from "@sol/ui";
import { eventMethods, scriptMethods, useDemo } from "./demo";

const {
  context,
  hostInfo,
  capabilities,
  output,
  error,
  busy,
  events,
  imageId,
  preview,
  paths,
  destination,
  history,
  processes,
  sources,
  selection,
  recording,
  scroll,
  form,
  devices,
  actions,
  run,
  selectFiles,
  systemAction,
  cancel,
  hideSubInput,
} = useDemo();
const groups = [
  { id: "runtime", name: "宿主与调用", namespaces: ["host", "commands"] },
  { id: "window", name: "窗口与 UI", namespaces: ["window", "ui"] },
  { id: "settings", name: "配置与存储", namespaces: ["settings", "storage"] },
  { id: "files", name: "文件与开发", namespaces: ["files", "developer"] },
  { id: "assets", name: "图片与资产", namespaces: ["assets", "icons", "ocr"] },
  { id: "clipboard", name: "剪贴板", namespaces: ["clipboard"] },
  { id: "screen", name: "截图与录制", namespaces: ["screen"] },
  {
    id: "system",
    name: "网络与系统",
    namespaces: ["network", "http", "browser", "process", "system", "notification", "log"],
  },
];
const group = ref("runtime");
const visibleActions = computed(() =>
  actions.filter((action) =>
    groups.find((item) => item.id === group.value)!.namespaces.includes(action.id.split(".")[0]!),
  ),
);
const selectedProcess = computed(() =>
  form.processIndex === "" ? null : processes.value[Number(form.processIndex)],
);
const video = computed(
  () => recording.value?.resultAssetId === imageId.value && recording.value?.format === "mp4",
);
const resultTab = ref("output");
const stateOutput = computed(() =>
  JSON.stringify(
    {
      context: context.value && {
        commandId: context.value.commandId,
        invocationId: context.value.invocationId,
        sessionId: context.value.sessionId,
        trigger: context.value.trigger,
        input: context.value.input,
      },
      hostInfo: hostInfo.value,
      capabilities: capabilities.value,
      selection: selection.value,
      recording: recording.value,
      scroll: scroll.value,
    },
    null,
    2,
  ),
);
</script>

<template>
  <div class="@container/demo flex h-full min-w-0 flex-col">
    <div class="shrink-0 border-b border-border px-4 py-3">
      <div class="flex items-center justify-between gap-3">
        <div>
          <h1 class="text-base font-semibold">SDK 能力演示</h1>
          <p class="mt-1 text-xs text-muted-foreground">
            {{ actions.length + eventMethods.length + scriptMethods.length }} 个方法 ·
            选择分类，填写参数，点击能力
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          @click="run(actions.find((action) => action.id === 'window.close')!)"
          >返回</Button
        >
      </div>
      <nav class="mt-3 flex flex-wrap gap-1" aria-label="演示分类">
        <button
          v-for="item in groups"
          :key="item.id"
          class="rounded-md px-2.5 py-1.5 text-xs"
          :class="
            group === item.id
              ? 'bg-accent text-accent-foreground'
              : 'text-muted-foreground hover:bg-muted'
          "
          :aria-pressed="group === item.id"
          @click="group = item.id"
        >
          {{ item.name }}
        </button>
      </nav>
    </div>
    <div
      class="grid min-h-0 flex-1 grid-rows-2 @min-[680px]/demo:grid-cols-[minmax(0,1fr)_280px] @min-[680px]/demo:grid-rows-1"
    >
      <ScrollArea class="min-h-0 min-w-0" data-testid="demo-controls" aria-label="参数与能力">
        <div class="space-y-4 p-4">
          <section class="space-y-3 rounded-lg border border-border p-3" aria-label="演示参数">
            <h2 class="text-xs font-semibold text-muted-foreground">演示参数</h2>
            <label class="block space-y-1 text-xs"
              ><span>演示文字</span><Input v-model="form.text" aria-label="演示文字"
            /></label>
            <div v-if="group === 'runtime'" class="space-y-3">
              <label class="block space-y-1 text-xs"
                ><span>请求系统权限的能力名</span><Input v-model="form.feature" aria-label="能力名"
              /></label>
              <p class="text-xs text-muted-foreground">
                脚本注册与 ready 握手见
                src/actions.ts；生命周期、主题和订阅事件见“事件”。覆盖层可通过搜索 sdk-overlay
                单独打开。
              </p>
            </div>
            <div v-if="group === 'window'" class="flex flex-wrap items-center gap-4 text-sm">
              <label class="flex items-center gap-2"
                ><input v-model="form.escapeEnabled" type="checkbox" />Esc 返回</label
              >
              <label class="flex items-center gap-2"
                ><input v-model="form.pinned" type="checkbox" />分离窗口置顶</label
              >
              <Button variant="outline" size="sm" @click="hideSubInput">隐藏宿主输入框</Button>
            </div>
            <label v-if="group === 'settings'" class="block space-y-1 text-xs"
              ><span>演示密钥（不会回显）</span
              ><Input
                v-model="form.secret"
                type="password"
                autocomplete="off"
                aria-label="演示密钥"
            /></label>
            <div v-if="group === 'files'" class="space-y-3">
              <div class="flex flex-wrap gap-2">
                <Button variant="outline" size="sm" :disabled="!!busy" @click="selectFiles(false)"
                  >选择文件</Button
                ><Button
                  variant="outline"
                  size="sm"
                  :disabled="!!busy"
                  @click="selectFiles(true, true)"
                  >选择打包输出目录</Button
                >
              </div>
              <p class="break-all text-xs text-muted-foreground">
                当前路径：{{ paths.map((path) => path.displayPath).join("、") || "未选择"
                }}<br />输出目录：{{ destination?.displayPath || "未选择" }}
              </p>
              <label class="block space-y-1 text-xs"
                ><span>相对文件路径（选择文件时留空）</span
                ><Input v-model="form.relativePath" aria-label="相对路径"
              /></label>
              <label class="block space-y-1 text-xs"
                ><span>新工程插件 ID</span
                ><Input v-model="form.projectId" aria-label="新工程插件 ID"
              /></label>
              <label class="flex items-center gap-3 text-xs"
                ><span>工程模板</span
                ><select
                  v-model="form.template"
                  class="rounded border border-border bg-background px-2 py-1"
                >
                  <option>mixed</option>
                  <option>script</option>
                  <option>ui</option>
                </select></label
              >
              <p class="text-xs text-muted-foreground">
                开发 API 需要官方身份，完整演示请使用 Sol
                内置版本。先在空目录创建工程；构建后重新选择工程根目录，校验、导入、重载或打包。已注册：{{
                  form.registeredId || "无"
                }}
              </p>
            </div>
            <div v-if="group === 'clipboard'" class="space-y-2">
              <label class="block space-y-1 text-xs"
                ><span>历史记录</span
                ><select
                  v-model="form.historyId"
                  aria-label="历史记录"
                  class="w-full rounded border border-border bg-background p-2"
                >
                  <option value="">先读取历史</option>
                  <option v-for="item in history" :key="item.id" :value="item.id">
                    {{ item.pinned ? "★ " : "" }}{{ item.preview.slice(0, 80) }}
                  </option>
                </select></label
              >
              <p class="text-xs text-muted-foreground">
                回贴目标是唤起 Sol
                前的应用；先在目标应用复制内容，再唤起本演示。图片和路径写入分别使用当前资产、所选路径。
              </p>
            </div>
            <div v-if="group === 'screen'" class="space-y-3">
              <div class="flex flex-wrap gap-3 text-xs">
                <label
                  >交互选择
                  <select
                    v-model="form.selectMode"
                    class="rounded border border-border bg-background px-2 py-1"
                  >
                    <option value="region">区域</option>
                    <option value="window">窗口</option>
                    <option value="display">显示器</option>
                  </select></label
                ><label
                  >录制格式
                  <select
                    v-model="form.format"
                    class="rounded border border-border bg-background px-2 py-1"
                  >
                    <option>mp4</option>
                    <option>gif</option>
                  </select></label
                >
              </div>
              <label class="block space-y-1 text-xs"
                ><span>捕获来源（枚举后选择，再签发边界）</span
                ><select
                  v-model="form.sourceId"
                  aria-label="捕获来源"
                  class="w-full rounded border border-border bg-background p-2"
                >
                  <option value="">未选择</option>
                  <option v-for="source in sources" :key="source.id" :value="source.id">
                    {{ source.kind }} · {{ source.name }}
                  </option>
                </select></label
              >
              <div class="flex flex-wrap gap-4 text-xs">
                <label class="flex items-center gap-2"
                  ><input v-model="form.systemAudio" type="checkbox" />系统声音<select
                    v-model="form.systemDevice"
                    class="max-w-48 rounded border border-border bg-background"
                  >
                    <option value="">默认设备</option>
                    <option
                      v-for="device in devices.filter((item) => item.kind === 'system')"
                      :key="device.id"
                      :value="device.id"
                    >
                      {{ device.name }}
                    </option>
                  </select></label
                ><label class="flex items-center gap-2"
                  ><input v-model="form.microphone" type="checkbox" />麦克风<select
                    v-model="form.microphoneDevice"
                    class="max-w-48 rounded border border-border bg-background"
                  >
                    <option value="">默认设备</option>
                    <option
                      v-for="device in devices.filter((item) => item.kind === 'microphone')"
                      :key="device.id"
                      :value="device.id"
                    >
                      {{ device.name }}
                    </option>
                  </select></label
                >
              </div>
              <p class="text-xs text-muted-foreground">
                GIF
                不含音频。手动滚动截图启动后，在目标窗口滚动，再点击结束。录制关闭时由宿主确认并清理任务。
              </p>
            </div>
            <div v-if="group === 'assets'" class="flex items-center gap-3 text-xs">
              <span>取色坐标</span
              ><Input
                v-model="form.x"
                type="number"
                min="0"
                class="w-24"
                aria-label="取色 X"
              /><Input v-model="form.y" type="number" min="0" class="w-24" aria-label="取色 Y" />
            </div>
            <div v-if="group === 'system'" class="space-y-3">
              <label class="block space-y-1 text-xs"
                ><span>HTTP URL（授权范围：https://httpbin.org/get、/post、/delay）</span
                ><Input v-model="form.httpUrl" aria-label="HTTP URL"
              /></label>
              <label class="block space-y-1 text-xs"
                ><span>浏览器 URL</span><Input v-model="form.browserUrl" aria-label="浏览器 URL"
              /></label>
              <label class="block space-y-1 text-xs"
                ><span>要结束的进程（枚举后选择）</span
                ><select
                  v-model="form.processIndex"
                  aria-label="要结束的进程"
                  class="w-full rounded border border-border bg-background p-2"
                >
                  <option value="">未选择</option>
                  <option
                    v-for="(process, index) in processes"
                    :key="process.pid + process.startedAt"
                    :value="String(index)"
                    :disabled="!process.terminationAllowed"
                  >
                    {{ process.name }} · PID {{ process.pid }}
                  </option>
                </select></label
              >
              <p v-if="selectedProcess" class="text-xs">
                选中：{{ selectedProcess.name }} · PID {{ selectedProcess.pid }}
              </p>
              <label class="flex items-center gap-3 text-xs"
                ><span>系统操作</span
                ><select
                  v-model="systemAction"
                  aria-label="系统操作"
                  class="rounded border border-border bg-background p-2"
                >
                  <option value="lock">锁屏</option>
                  <option value="sleep">睡眠</option>
                  <option value="empty-recycle-bin">清空回收站</option>
                </select></label
              >
            </div>
          </section>
          <section aria-label="SDK 能力">
            <div class="mb-2 flex items-center justify-between text-xs">
              <h2 class="font-semibold">可用能力</h2>
              <span class="text-muted-foreground">{{ visibleActions.length }} 项</span>
            </div>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <button
                v-for="action in visibleActions"
                :key="action.id"
                class="min-w-0 rounded-lg border border-border bg-card px-3 py-2.5 text-left hover:bg-muted disabled:opacity-50"
                :disabled="!!busy"
                @click="
                  resultTab = 'output';
                  run(action);
                "
              >
                <span class="block text-sm">{{ action.label }}</span>
                <code class="mt-1 block break-all text-[11px] text-muted-foreground"
                  >sol.{{ action.id }}</code
                >
              </button>
            </div>
          </section>
        </div>
      </ScrollArea>
      <ScrollArea
        class="min-h-0 min-w-0 border-t border-border @min-[680px]/demo:border-t-0 @min-[680px]/demo:border-l"
        data-testid="demo-results"
        aria-label="结果与事件"
      >
        <aside class="space-y-3 p-4" aria-label="执行结果">
          <div v-if="busy" class="flex flex-wrap items-center justify-between gap-2 text-xs">
            <span class="break-all">执行中：{{ busy }}</span>
            <Button variant="outline" size="sm" @click="cancel">取消当前请求</Button>
          </div>
          <p
            v-if="error"
            role="alert"
            class="break-all rounded-md border border-destructive/30 p-3 text-sm text-destructive"
          >
            {{ error }}
          </p>
          <section class="overflow-hidden rounded-lg border border-border">
            <nav class="flex gap-1 border-b border-border p-2" aria-label="执行结果分类">
              <button
                v-for="item in [
                  { id: 'output', name: '返回值' },
                  { id: 'events', name: '事件' },
                  { id: 'state', name: '状态' },
                ]"
                :key="item.id"
                class="rounded-md px-2.5 py-1.5 text-xs"
                :class="
                  resultTab === item.id
                    ? 'bg-accent text-accent-foreground'
                    : 'text-muted-foreground hover:bg-muted'
                "
                :aria-pressed="resultTab === item.id"
                @click="resultTab = item.id"
              >
                {{ item.name }}
              </button>
            </nav>
            <pre
              class="whitespace-pre-wrap break-all p-3 text-[11px] leading-relaxed"
              :aria-label="
                resultTab === 'output'
                  ? '最近返回值'
                  : resultTab === 'events'
                    ? '事件与订阅'
                    : '调用与任务状态'
              "
              >{{
                resultTab === "output"
                  ? output || "点击一个能力开始演示。"
                  : resultTab === "events"
                    ? events.join("\n") || "等待事件"
                    : stateOutput
              }}</pre>
          </section>
          <div v-if="preview" class="rounded-lg border border-border p-3">
            <video v-if="video" :src="preview" controls class="max-h-64 max-w-full" />
            <img v-else :src="preview" alt="SDK 资产预览" class="max-h-64 max-w-full" />
            <p class="mt-2 break-all text-[11px] text-muted-foreground">{{ imageId }}</p>
          </div>
          <p class="text-[11px] leading-relaxed text-muted-foreground">
            返回值显示最近一次调用；事件记录订阅与生命周期；状态包含调用上下文、权限及捕获任务。
          </p>
        </aside>
      </ScrollArea>
    </div>
  </div>
</template>
