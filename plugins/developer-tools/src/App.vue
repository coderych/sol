<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { sol, type InvocationContext, type PathItem, type ManifestDiagnostic } from "@sol/sdk";
import {
  Button,
  Input,
  Label,
  ScrollArea,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@sol/ui";

const pluginVersion = __PLUGIN_VERSION__;
const context = ref<InvocationContext | null>(null);
const root = ref<PathItem | null>(null);
const destination = ref<PathItem | null>(null);
const packaged = ref<string | null>(null);
const template = ref<"script" | "ui" | "mixed">("mixed");
const pluginId = ref("com.example.toolbox");
const name = ref("工具箱");
const origin = ref("");
const registeredId = ref("");
const busy = ref(false);
const message = ref("");
const diagnostics = ref<ManifestDiagnostic[]>([]);
const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
});
onBeforeUnmount(unsubscribe);
void sol.commands.ready();

function notify(message: string): void {
  const current = context.value;
  if (!current) return;
  void sol.notification
    .show(
      { title: "插件开发工具", body: message },
      { invocationId: current.invocationId, signal: current.signal },
    )
    .catch(() => {});
}

async function act(
  action:
    | "select"
    | "create"
    | "validate"
    | "register"
    | "reload"
    | "destination"
    | "package"
    | "export",
) {
  const ctx = context.value;
  if (!ctx || busy.value) return;
  busy.value = true;
  message.value = "";
  diagnostics.value = [];
  const options = { invocationId: ctx.invocationId, signal: ctx.signal };
  try {
    if (action === "destination") {
      const selected = await sol.files.select({ mode: "directory", access: "read-write" }, options);
      if (selected[0]) destination.value = selected[0];
    } else if (action === "package" && root.value && destination.value) {
      const asset = await sol.developer.package(
        root.value.pathToken,
        destination.value.pathToken,
        options,
      );
      if (packaged.value) await sol.assets.release(packaged.value);
      packaged.value = asset;
      message.value = "插件包已保存到输出目录，可在插件管理中安装。";
    } else if (action === "export" && packaged.value) {
      const result = await sol.assets.export(
        packaged.value,
        { suggestedName: "plugin.zip" },
        options,
      );
      message.value = result.saved
        ? `已另存为 ${result.displayPath}`
        : "已取消另存，插件包仍保留。";
    } else if (action === "select") {
      const selected = await sol.files.select({ mode: "directory", access: "read-write" }, options);
      if (selected[0]) {
        root.value = selected[0];
        registeredId.value = "";
      }
    } else if (action === "reload" && registeredId.value) {
      await sol.developer.reload(registeredId.value, options);
      message.value = "开发插件已重载，可从搜索重新运行指令。";
    } else if (action === "register" && root.value) {
      registeredId.value = await sol.developer.register(
        root.value.pathToken,
        origin.value.trim() || null,
        options,
      );
      message.value = `已注册 ${registeredId.value}，可从搜索运行指令。`;
    } else if (root.value && action === "create") {
      await sol.developer.createProject(
        {
          rootToken: root.value.pathToken,
          template: template.value,
          id: pluginId.value,
          name: name.value,
        },
        options,
      );
      message.value = "工程已创建。在终端执行下方命令，然后校验构建产物。";
    } else if (root.value) {
      diagnostics.value = await sol.developer.validate(root.value.pathToken, options);
      if (!diagnostics.value.length) message.value = "清单、入口和构建产物校验通过。";
    }
  } catch (cause) {
    notify(cause instanceof Error ? cause.message : String(cause));
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <ScrollArea class="h-full">
    <div class="space-y-5 p-4">
      <div>
        <div class="flex items-center gap-2">
          <h1 class="text-lg font-semibold">创建或导入插件</h1>
          <span
            class="rounded-full border border-border px-2 py-0.5 font-mono text-[10px] text-muted-foreground"
            >v{{ pluginVersion }}</span
          >
        </div>
        <p class="mt-1 text-sm text-muted-foreground">创建时选择空目录，导入时选择已有工程目录。</p>
      </div>
      <div class="flex items-center gap-3">
        <Button variant="outline" :disabled="busy" @click="act('select')">选择工程目录</Button>
        <p class="min-w-0 select-text break-all text-sm">
          {{ root?.displayPath ?? "尚未选择目录" }}
        </p>
      </div>
      <div class="grid gap-4 sm:grid-cols-2">
        <div class="space-y-2">
          <Label for="plugin-id">插件 ID</Label>
          <Input id="plugin-id" v-model="pluginId" :disabled="busy" />
        </div>
        <div class="space-y-2">
          <Label for="plugin-name">插件名称</Label>
          <Input id="plugin-name" v-model="name" :disabled="busy" />
        </div>
        <div class="space-y-2">
          <Label for="plugin-template">工程模板</Label>
          <Select v-model="template" :disabled="busy">
            <SelectTrigger id="plugin-template"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem value="mixed">混合：复制输入与查看页面</SelectItem>
              <SelectItem value="script">脚本：复制输入</SelectItem>
              <SelectItem value="ui">页面：查看输入</SelectItem>
            </SelectContent>
          </Select>
        </div>
      </div>
      <div class="flex flex-wrap gap-2">
        <Button :disabled="busy || !root" @click="act('create')">创建工程</Button>
        <Button variant="outline" :disabled="busy || !root" @click="act('validate')"
          >校验构建产物</Button
        >
      </div>
      <div class="space-y-3 border-t border-border pt-4">
        <Label for="development-origin">开发服务器来源（可选，仅 Sol 调试版）</Label>
        <Input
          id="development-origin"
          v-model="origin"
          placeholder="http://127.0.0.1:5173"
          :disabled="busy"
        />
        <p class="text-sm text-muted-foreground">
          留空读取本地构建产物。服务器需按工程相对路径提供 dist 和
          assets；注册或重载时才读取，页面通过宿主权限运行。
        </p>
        <div class="flex flex-wrap gap-2">
          <Button :disabled="busy || !root" @click="act('register')">注册并授权</Button>
          <Button variant="outline" :disabled="busy || !registeredId" @click="act('reload')"
            >重载开发插件</Button
          >
        </div>
      </div>
      <div class="space-y-3 border-t border-border pt-4">
        <h2 class="text-sm font-medium">打包与导出</h2>
        <p class="text-sm text-muted-foreground">
          只打包清单、dist 和 assets。按插件 ID 与版本命名，已有文件不会被覆盖。
        </p>
        <Button variant="outline" :disabled="busy" @click="act('destination')">选择输出目录</Button>
        <p class="select-text break-all text-sm">
          {{ destination?.displayPath ?? "尚未选择输出目录" }}
        </p>
        <div class="flex gap-2">
          <Button :disabled="busy || !root || !destination" @click="act('package')"
            >打包插件</Button
          >
          <Button variant="outline" :disabled="busy || !packaged" @click="act('export')"
            >另存插件包</Button
          >
        </div>
      </div>
      <p v-if="message" role="status" class="text-sm">{{ message }}</p>
      <ul
        v-if="diagnostics.length"
        class="space-y-2 text-sm text-destructive"
        aria-label="校验问题"
      >
        <li v-for="(diagnostic, index) in diagnostics" :key="index">
          <code class="select-text">{{ diagnostic.path }}</code
          >：{{ diagnostic.message }}
        </li>
      </ul>
      <div class="space-y-2 border-t border-border pt-4">
        <p class="text-sm text-muted-foreground">在所选目录的终端中安装依赖并构建：</p>
        <pre class="select-text text-sm">
vp install
vp run build</pre>
      </div>
    </div>
  </ScrollArea>
</template>
