<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { sol, type InvocationContext } from "@sol/sdk";
import DemoView from "./views/DemoView.vue";
import WindowsView from "./views/WindowsView.vue";

// 全部 ui 指令共享同一入口（dist/index.html）：单一 app 实例内按进入指令的
// commandCode 用 v-if 路由视图，不再为每类指令维护独立 HTML 入口与 app 实例。
// 路由保持 sticky（onLeave 不清空）：分离窗口内 context 归零时视图不至于白屏。
const route = ref("");
const initialContext = ref<InvocationContext | null>(null);
const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  route.value = ctx.commandCode;
  initialContext.value = ctx;
});
onBeforeUnmount(unsubscribe);
</script>

<template>
  <WindowsView v-if="route.startsWith('window-')" :initial-context="initialContext" />
  <DemoView v-else />
</template>
