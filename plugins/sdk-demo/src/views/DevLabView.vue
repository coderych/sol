<script setup lang="ts">
import { ref } from "vue";
import { sol } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { busy, runStep, invocationOptions } = useLabRuntime();

const parentDir = ref("");
const projectId = ref("com.example.demo-plugin");
const projectName = ref("示例插件");
const projectRoot = ref("");
const devOrigin = ref("http://localhost:5173");

const pickParent = () =>
  runStep("files.select", "选择工程父目录", async () => {
    const items = await sol.files.select(
      { mode: "directory", multiple: false, access: "read-write" },
      invocationOptions() ?? {},
    );
    if (items[0]) parentDir.value = items[0].displayPath;
    return items;
  });

const createProject = () =>
  runStep("developer.createProject", "创建插件工程", async () => {
    const info = await sol.developer.createProject(
      {
        parent: parentDir.value,
        id: projectId.value,
        name: projectName.value,
        kind: "ui",
        language: "ts",
        framework: "vue",
      },
      invocationOptions() ?? {},
    );
    projectRoot.value = info.root;
    return info;
  });

const inspectProject = () =>
  runStep("developer.projectInfo", "读取工程信息", () =>
    sol.developer.projectInfo(projectRoot.value, invocationOptions() ?? {}),
  );

const updateProject = () =>
  runStep("developer.updateProject", "更新工程名称", () =>
    sol.developer.updateProject(
      projectRoot.value,
      { name: `${projectName.value} (Updated)` },
      invocationOptions() ?? {},
    ),
  );

const registerDev = () =>
  runStep("developer.register", "注册开发预览", () =>
    sol.developer.register(projectRoot.value, devOrigin.value || null, invocationOptions() ?? {}),
  );

const reloadDev = () =>
  runStep("developer.reload", "重载开发插件", () =>
    sol.developer.reload(projectId.value, invocationOptions() ?? {}),
  );

const openDev = () =>
  runStep("developer.open", "打开开发插件", () =>
    sol.developer.open(projectId.value, invocationOptions() ?? {}),
  );

const stopDev = () =>
  runStep("developer.stop", "停止开发预览", () =>
    sol.developer.stop(projectId.value, invocationOptions() ?? {}),
  );

const validateDev = () =>
  runStep("developer.validate", "校验插件清单", () =>
    sol.developer.validate(projectRoot.value, invocationOptions() ?? {}),
  );

const packageDev = () =>
  runStep("developer.package", "打包插件产物", async () => {
    const items = await sol.files.select(
      { mode: "directory", multiple: false, access: "read-write" },
      invocationOptions() ?? {},
    );
    if (!items[0]) return { cancelled: true };
    return sol.developer.package(projectRoot.value, items[0].pathToken, invocationOptions() ?? {});
  });

const revealDev = () =>
  runStep("developer.reveal", "定位工程目录", () =>
    sol.developer.reveal(projectRoot.value, invocationOptions() ?? {}),
  );
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">插件工程全生命周期 (developer.*)</h2>
      <p class="mb-2 text-xs text-muted-foreground">
        开发注册插件受宿主沙盒限制不可声明
        <code class="font-mono">developer:manage</code>，在此调用会演示
        <code class="font-mono">PERMISSION_DENIED</code> 权限拦截。
      </p>
      <div class="mb-2 grid grid-cols-1 gap-2 @md/demo:grid-cols-2">
        <div class="flex items-center gap-2">
          <Input v-model="parentDir" class="h-8 text-xs" placeholder="父目录路径" />
          <Button size="sm" variant="outline" :disabled="!!busy" @click="pickParent">选目录</Button>
        </div>
        <Input v-model="projectRoot" class="h-8 text-xs" placeholder="工程根目录 (root)" />
        <Input v-model="projectId" class="h-8 text-xs" placeholder="插件 ID" />
        <Input v-model="projectName" class="h-8 text-xs" placeholder="插件名称" />
        <Input v-model="devOrigin" class="h-8 text-xs" placeholder="开发服务器 URL" />
      </div>
      <div class="flex flex-wrap gap-1.5">
        <Button size="sm" :disabled="!!busy || !parentDir" @click="createProject">创建工程</Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !projectRoot"
          @click="inspectProject"
        >
          工程信息
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !projectRoot"
          @click="updateProject"
        >
          更新清单
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy || !projectRoot" @click="registerDev">
          注册预览
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="reloadDev">重载</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="openDev">打开指令</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="stopDev">停止预览</Button>
        <Button size="sm" variant="outline" :disabled="!!busy || !projectRoot" @click="validateDev">
          校验清单
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy || !projectRoot" @click="packageDev">
          打包 ZIP
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy || !projectRoot" @click="revealDev">
          定位目录
        </Button>
      </div>
    </div>
  </div>
</template>
