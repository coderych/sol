<script setup lang="ts">
import { ref } from "vue";
import { sol, SolError } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { busy, sharedState, runStep, invocationOptions } = useLabRuntime();

const initialDirectory = sharedState.selectedPaths.find((item) => item.kind === "directory");
const activeToken = ref(initialDirectory?.pathToken ?? "");
const activeDisplayPath = ref(initialDirectory?.displayPath ?? "");
const relativePath = ref("demo-note.txt");
const fileContent = ref("Hello from Sol SDK Files Lab!\n");
const entries = ref<Array<{ name: string; kind: string; size?: number }>>([]);

const execCommand = ref("git status");
const execCwd = ref("");

const privateKey = ref("notes/scratch.md");
const privateContent = ref("# 私有数据区笔记\n不占用宿主文件授权。");
const privateFiles = ref<string[]>([]);

const selectDirectory = () =>
  runStep("files.select", "选择读写授权目录", async () => {
    const items = await sol.files.select(
      { mode: "directory", multiple: false, access: "read-write" },
      invocationOptions() ?? {},
    );
    if (items.length > 0) {
      sharedState.selectedPaths = items;
      activeToken.value = items[0]!.pathToken;
      activeDisplayPath.value = items[0]!.displayPath;
    }
    return items;
  });

const restorePath = () =>
  runStep("files.restore", "按路径记忆恢复目录授权", async () => {
    const item = await sol.files.restore(
      { displayPath: activeDisplayPath.value, write: true },
      invocationOptions() ?? {},
    );
    activeToken.value = item.pathToken;
    activeDisplayPath.value = item.displayPath;
    sharedState.selectedPaths = [item];
    return item;
  });

const listDir = () =>
  runStep("files.list", "列出授权目录内容", async () => {
    const list = await sol.files.list(activeToken.value, "", invocationOptions() ?? {});
    entries.value = list;
    return list;
  });

const writeFile = () =>
  runStep("files.writeText", "写入文本文件", () =>
    sol.files.writeText(
      activeToken.value,
      relativePath.value,
      fileContent.value,
      true,
      invocationOptions() ?? {},
    ),
  );

const readFile = () =>
  runStep("files.readText", "读取文本文件", async () => {
    const text = await sol.files.readText(
      activeToken.value,
      relativePath.value,
      invocationOptions() ?? {},
    );
    fileContent.value = text;
    return text;
  });

const readBinaryFile = () =>
  runStep("files.readBinary", "读取二进制文件", async () => {
    const bytes = await sol.files.readBinary(
      activeToken.value,
      relativePath.value,
      invocationOptions() ?? {},
    );
    const head = Array.from(bytes.slice(0, 16))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join(" ");
    return { byteLength: bytes.byteLength, headHex: head };
  });

const createFolder = () =>
  runStep("files.mkdir", "新建子目录", async () => {
    const dir = relativePath.value.trim() || "sol-demo-dir";
    await sol.files.mkdir(activeToken.value, dir, invocationOptions() ?? {});
    return { created: dir };
  });

const saveAs = () =>
  runStep("files.selectSave", "打开另存为并写入", async () => {
    const target = await sol.files.selectSave(
      { suggestedName: relativePath.value || "export.txt" },
      invocationOptions() ?? {},
    );
    if (!target) return { cancelled: true };
    await sol.files.writeText(
      target.pathToken,
      "",
      fileContent.value,
      true,
      invocationOptions() ?? {},
    );
    return target;
  });

const openSelected = () =>
  runStep("files.open", "用系统默认应用打开", () =>
    sol.files.open(activeToken.value, invocationOptions()),
  );

const revealSelected = () =>
  runStep("files.reveal", "在文件管理器中定位", () =>
    sol.files.reveal(activeToken.value, invocationOptions() ?? {}),
  );

const trashFile = () =>
  runStep("files.trash", "将文件移入回收站", () =>
    sol.files.trash(activeToken.value, relativePath.value, invocationOptions()),
  );

const removeFile = () =>
  runStep("files.remove", "永久删除授权文件", () =>
    sol.files.remove(activeToken.value, relativePath.value, invocationOptions() ?? {}),
  );

const runShellExec = () =>
  runStep("process.exec", "在授权目录执行命令", async () => {
    try {
      return await sol.process.exec(
        {
          token: activeToken.value,
          command: execCommand.value,
          cwd: execCwd.value || undefined,
          timeoutMs: 15_000,
        },
        invocationOptions(),
      );
    } catch (err) {
      if (err instanceof SolError && err.code === "CONFIRM_REQUIRED") {
        const ok = await sol.ui.confirm({
          title: "危险命令二次确认",
          message: `宿主拦截了潜在危险命令：${execCommand.value}\n\n${err.message}\n是否确认携带 confirmed: true 重试？`,
          confirmLabel: "确认执行",
          cancelLabel: "取消",
        });
        if (!ok) return { cancelled: true, reason: err.message };
        return await sol.process.exec(
          {
            token: activeToken.value,
            command: execCommand.value,
            cwd: execCwd.value || undefined,
            timeoutMs: 15_000,
            confirmed: true,
          },
          invocationOptions(),
        );
      }
      throw err;
    }
  });

const writePrivate = () =>
  runStep("storage.fileWrite", "写入私有文件", () =>
    sol.storage.fileWrite(privateKey.value, privateContent.value),
  );

const readPrivate = () =>
  runStep("storage.fileRead", "读取私有文件", async () => {
    const text = await sol.storage.fileRead(privateKey.value);
    if (text !== null) privateContent.value = text;
    return text;
  });

const listPrivate = () =>
  runStep("storage.fileList", "列出私有文件", async () => {
    const list = await sol.storage.fileList("");
    privateFiles.value = list;
    return list;
  });

const removePrivate = () =>
  runStep("storage.fileRemove", "删除私有文件", () => sol.storage.fileRemove(privateKey.value));

const loadWorkspaces = () =>
  runStep("workspace.recent", "读取编辑器最近工作区", async () => {
    const res = await sol.workspace.recent(invocationOptions());
    sharedState.workspaces = res.items;
    return res;
  });

const openWorkspace = (source: "vscode" | "vscode-insiders" | "idea", path: string) =>
  runStep("workspace.open", `打开工作区 (${source})`, () =>
    sol.workspace.open({ source, path, newWindow: true }, invocationOptions()),
  );
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">1. 授权目录浏览器与文件读写 (files.*)</h2>
      <div class="mb-2 flex flex-wrap items-center gap-2">
        <Button size="sm" :disabled="!!busy" @click="selectDirectory">选择目录</Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !activeDisplayPath"
          @click="restorePath"
        >
          记忆恢复授权
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy || !activeToken" @click="listDir">
          列出目录
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !activeToken"
          @click="openSelected"
        >
          默认打开
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !activeToken"
          @click="revealSelected"
        >
          资源管理器定位
        </Button>
      </div>
      <Input
        v-model="activeDisplayPath"
        class="mb-2 h-8 text-xs"
        placeholder="已授权路径 (displayPath)"
      />
      <div class="mb-2 grid grid-cols-1 gap-2 @md/demo:grid-cols-3">
        <Input v-model="relativePath" class="h-8 text-xs" placeholder="相对文件路径" />
        <div class="flex flex-wrap gap-1.5 @md/demo:col-span-2">
          <Button size="sm" :disabled="!!busy || !activeToken" @click="writeFile">写入</Button>
          <Button size="sm" variant="outline" :disabled="!!busy || !activeToken" @click="readFile">
            读取
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !activeToken"
            @click="readBinaryFile"
          >
            读取二进制
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !activeToken"
            @click="createFolder"
          >
            新建目录
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="saveAs">另存为</Button>
          <Button size="sm" variant="outline" :disabled="!!busy || !activeToken" @click="trashFile">
            移入回收站
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !activeToken"
            @click="removeFile"
          >
            永久删除
          </Button>
        </div>
      </div>
      <textarea
        v-model="fileContent"
        rows="3"
        class="w-full rounded-md border border-border bg-background p-2 font-mono text-xs"
      />
      <div v-if="entries.length" class="mt-2 flex max-h-24 flex-wrap gap-1 overflow-auto text-xs">
        <button
          v-for="item in entries"
          :key="item.name"
          type="button"
          class="rounded border border-border px-2 py-0.5 hover:bg-muted"
          @click="item.kind === 'file' && (relativePath = item.name)"
        >
          {{ item.kind === "directory" ? "📁" : "📄" }} {{ item.name }}
        </button>
      </div>
    </div>

    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">2. 沙盒命令执行与危险拦截 (process.exec)</h2>
      <p class="mb-2 text-xs text-muted-foreground">
        在已授权目录内执行命令（已声明独立高危权限
        <code class="font-mono">process:exec</code>）。尝试危险命令（如
        <code class="font-mono">rm -rf ./temp</code>）会先触发
        <code class="font-mono">CONFIRM_REQUIRED</code>，确认后携带
        <code class="font-mono">confirmed: true</code> 重试。
      </p>
      <div
        v-if="!activeToken"
        class="mb-2 flex flex-wrap items-center justify-between gap-2 rounded-md border border-dashed border-amber-500/40 bg-amber-500/10 px-2.5 py-1.5 text-xs text-amber-700 dark:text-amber-300"
      >
        <span>需先授权读写目录作为工作目录后才能执行命令。</span>
        <Button size="sm" variant="secondary" :disabled="!!busy" @click="selectDirectory">
          选择授权目录
        </Button>
      </div>
      <div v-else class="mb-2 text-xs text-muted-foreground">
        当前工作目录：<code class="rounded bg-muted px-1.5 py-0.5 font-mono">{{
          activeDisplayPath
        }}</code>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <Input
          v-model="execCommand"
          class="h-8 flex-1 font-mono text-xs"
          placeholder="Shell 命令"
        />
        <Input
          v-model="execCwd"
          class="h-8 w-32 font-mono text-xs"
          placeholder="相对 cwd（可选）"
        />
        <Button size="sm" :disabled="!!busy || !activeToken" @click="runShellExec">执行</Button>
        <Button size="sm" variant="outline" @click="execCommand = 'echo sol-demo'">
          填入示例命令
        </Button>
      </div>
    </div>

    <div class="grid grid-cols-1 gap-4 @lg/demo:grid-cols-2">
      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">3. 插件私有文件区 (storage.file*)</h2>
        <div class="mb-2 flex items-center gap-2">
          <Input v-model="privateKey" class="h-8 text-xs" placeholder="私有文件 key" />
          <Button size="sm" :disabled="!!busy" @click="writePrivate">写入</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="readPrivate">读取</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="listPrivate">列表</Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="removePrivate"
            >删除</Button
          >
        </div>
        <textarea
          v-model="privateContent"
          rows="2"
          class="w-full rounded-md border border-border bg-background p-2 font-mono text-xs"
        />
        <p v-if="privateFiles.length" class="mt-1 font-mono text-xs text-muted-foreground">
          {{ privateFiles.join(", ") }}
        </p>
      </div>

      <div class="rounded-lg border border-border bg-card p-3">
        <div class="mb-2 flex items-center justify-between">
          <h2 class="text-sm font-semibold">4. 编辑器最近工作区 (workspace.*)</h2>
          <Button size="sm" :disabled="!!busy" @click="loadWorkspaces">扫描工作区</Button>
        </div>
        <div class="max-h-32 space-y-1 overflow-auto text-xs">
          <p v-if="!sharedState.workspaces.length" class="text-muted-foreground">
            点击「扫描工作区」读取 VS Code / IDEA 最近项目
          </p>
          <div
            v-for="ws in sharedState.workspaces.slice(0, 8)"
            :key="`${ws.source}:${ws.path}`"
            class="flex items-center justify-between gap-2 rounded border border-border px-2 py-1"
          >
            <div class="min-w-0">
              <div class="truncate font-medium">{{ ws.name }}</div>
              <div class="truncate text-muted-foreground">{{ ws.sourceName }} · {{ ws.path }}</div>
            </div>
            <Button
              size="sm"
              variant="outline"
              :disabled="!!busy"
              @click="openWorkspace(ws.source, ws.path)"
            >
              打开
            </Button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
