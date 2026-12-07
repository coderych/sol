<script setup__SCRIPT_ATTR__>
import { onBeforeUnmount, ref } from "vue";
import { sol } from "@sol/sdk";
import { Button } from "@sol/ui";

const context = ref();
const count = ref(0);
const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
});
onBeforeUnmount(unsubscribe);
void sol.commands.ready();
</script>

<template>
  <div class="flex h-full flex-col gap-4 p-6">
    <header class="flex items-center gap-3">
      <span
        class="flex size-9 items-center justify-center rounded-xl bg-primary text-sm font-semibold text-primary-foreground"
        >V</span
      >
      <div class="min-w-0">
        <h1 class="truncate text-base font-semibold">__PLUGIN_NAME__</h1>
        <p class="text-xs text-muted-foreground">Vue 3 + Sol SDK</p>
      </div>
    </header>
    <section class="rounded-xl border border-border bg-card p-4">
      <p class="text-xs font-medium text-muted-foreground">进入时的关键词</p>
      <p class="mt-1 min-h-6 break-all text-sm">
        {{ context?.query || "在启动器中输入内容后回车" }}
      </p>
    </section>
    <div class="flex items-center gap-2">
      <Button size="sm" @click="count += 1">点击 {{ count }}</Button>
      <Button size="sm" variant="outline" @click="count = 0">重置</Button>
    </div>
    <p class="mt-auto text-xs text-muted-foreground">
      修改 src/App.vue，开发服务器会热更新此页面。
    </p>
  </div>
</template>
