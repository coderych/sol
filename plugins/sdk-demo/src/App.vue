<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { sol } from "@sol/sdk";
import { Button, ScrollArea } from "@sol/ui";
import { useLabRuntime } from "./composables/use-lab-runtime";
import LabOutputBar from "./components/LabOutputBar.vue";
import OverviewView from "./views/OverviewView.vue";
import FilesLabView from "./views/FilesLabView.vue";
import MediaLabView from "./views/MediaLabView.vue";
import AutomationLabView from "./views/AutomationLabView.vue";
import ClipboardLabView from "./views/ClipboardLabView.vue";
import NetSysLabView from "./views/NetSysLabView.vue";
import DevLabView from "./views/DevLabView.vue";
import ChildView from "./views/ChildView.vue";
import WindowsView from "./views/WindowsView.vue";

const pluginVersion = __PLUGIN_VERSION__;
const { context, activeRoute, runStep } = useLabRuntime();

// 支持用户在 demo 主台内点击切换场景，也支持通过启动器多指令直接进入对应场景。
const viewRoute = ref(activeRoute.value);
watch(activeRoute, (next) => {
  viewRoute.value = next;
});

const navTabs = [
  { id: "demo", label: "总览" },
  { id: "files-lab", label: "文件与执行" },
  { id: "media-lab", label: "媒体与取色" },
  { id: "automation-lab", label: "搜索与自动化" },
  { id: "clipboard-lab", label: "剪贴板" },
  { id: "net-sys-lab", label: "网络与系统" },
  { id: "dev-lab", label: "开发工具链" },
];

const isStandaloneWindow = computed(() => viewRoute.value.startsWith("window-"));
const closeWindow = () => runStep("window.close", "关闭当前窗口", () => sol.window.close());
</script>

<template>
  <WindowsView v-if="isStandaloneWindow" :initial-context="context" />
  <div v-else class="@container/demo flex h-full min-w-0 flex-col bg-background">
    <header class="shrink-0 border-b border-border px-4 py-2.5">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <h1 class="text-sm font-semibold">SDK 场景实验室</h1>
          <span
            class="rounded-full border border-border px-2 py-0.5 font-mono text-xs text-muted-foreground"
          >
            v{{ pluginVersion }}
          </span>
          <span class="rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-muted-foreground">
            {{ viewRoute }}
          </span>
        </div>
        <Button variant="outline" size="sm" @click="closeWindow"> 返回 </Button>
      </div>
      <nav v-if="viewRoute !== 'child'" class="mt-2 flex flex-wrap gap-1" aria-label="场景导航">
        <button
          v-for="tab in navTabs"
          :key="tab.id"
          type="button"
          class="rounded-md px-2.5 py-1 text-xs transition-colors"
          :class="
            viewRoute === tab.id
              ? 'bg-accent font-medium text-accent-foreground'
              : 'text-muted-foreground hover:bg-muted'
          "
          :aria-pressed="viewRoute === tab.id"
          @click="viewRoute = tab.id"
        >
          {{ tab.label }}
        </button>
      </nav>
    </header>

    <ScrollArea class="min-h-0 flex-1">
      <ChildView v-if="viewRoute === 'child'" />
      <FilesLabView v-else-if="viewRoute === 'files-lab'" />
      <MediaLabView v-else-if="viewRoute === 'media-lab'" />
      <AutomationLabView v-else-if="viewRoute === 'automation-lab'" />
      <ClipboardLabView v-else-if="viewRoute === 'clipboard-lab'" />
      <NetSysLabView v-else-if="viewRoute === 'net-sys-lab'" />
      <DevLabView v-else-if="viewRoute === 'dev-lab'" />
      <OverviewView v-else @navigate="viewRoute = $event" />
    </ScrollArea>

    <LabOutputBar />
  </div>
</template>
