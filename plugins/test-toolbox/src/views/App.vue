<script setup lang="ts">
import { ref, onBeforeUnmount } from "vue";
import { sol, type InvocationContext } from "@sol/sdk";
import { Button, Input, ScrollArea } from "@sol/ui";
const context = ref<InvocationContext | null>(null);
const draft = ref("");
const error = ref("");
const entries = ref(0);
const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  entries.value++;
});
async function copy(): Promise<void> {
  const ctx = context.value;
  if (!ctx) return;
  try {
    await sol.clipboard.writeText(ctx.input?.kind === "text" ? ctx.input.text : ctx.query, {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
  } catch (cause) {
    error.value = String(cause);
  }
}
void sol.commands.ready();
onBeforeUnmount(unsubscribe);
</script>
<template>
  <ScrollArea class="h-full"
    ><div class="space-y-4 p-4">
      <h1 class="text-lg font-semibold">输入与页面状态</h1>
      <p class="text-sm text-muted-foreground">
        进入次数：{{ entries }}。分离后草稿与滚动位置应保留。
      </p>
      <Input v-model="draft" placeholder="输入草稿，再分离窗口" />
      <Button @click="copy">复制当前输入</Button>
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <pre
        class="select-text whitespace-pre-wrap break-all rounded-md border border-border p-3 text-sm"
        >{{
          JSON.stringify(
            context && {
              query: context.query,
              trigger: context.trigger,
              input: context.input,
              invocationId: context.invocationId,
              sessionId: context.sessionId,
            },
            null,
            2,
          )
        }}</pre>
      <p
        v-for="row in 30"
        :key="row"
        class="border-b border-border py-2 text-sm text-muted-foreground"
      >
        状态验证 {{ row }}
      </p>
    </div></ScrollArea
  >
</template>
